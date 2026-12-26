use std::path::{Path, PathBuf};
use chrono::Utc;
use tokio::sync::RwLock;

use crate::crypto::{generate_token, SecretBox};
use crate::models::{
    default_api_scopes, ApiKeyPublicView, ApiKeyRecord, PersistedState, TrackerConfig,
};

pub struct StateStore {
    path: PathBuf,
    secret_box: SecretBox,
    inner: RwLock<PersistedState>,
}

impl StateStore {
    pub fn load_or_init(
        data_dir: &Path,
        master_key: &str,
        initial_api_key: Option<String>,
        default_timeout_secs: u64,
    ) -> anyhow::Result<Self> {
        std::fs::create_dir_all(data_dir)?;
        let path = data_dir.join("state.json");
        let secret_box = SecretBox::from_passphrase(master_key);

        let mut state = if path.exists() {
            let raw = std::fs::read_to_string(&path)?;
            serde_json::from_str::<PersistedState>(&raw)?
        } else {
            PersistedState {
                version: 1,
                trackers: default_trackers(default_timeout_secs),
                api_keys: Vec::new(),
            }
        };

        // Гарантируем, что все 8 встроенных трекеров присутствуют
        for def in default_trackers(default_timeout_secs) {
            if !state.trackers.iter().any(|t| t.slug == def.slug) {
                state.trackers.push(def);
            }
        }
        state.trackers.sort_by_key(|t| t.id);

        // Миграция старых plaintext API-ключей в зашифрованный формат `enc:v1:...`
        for rec in &mut state.api_keys {
            if !rec.key.starts_with("enc:v1:") {
                let plain = rec.key.clone();
                rec.key_prefix = make_key_prefix(&plain);
                rec.key = secret_box.encrypt(&plain)?;
            } else if rec.key_prefix.is_empty() {
                if let Ok(plain) = secret_box.decrypt(&rec.key) {
                    rec.key_prefix = make_key_prefix(&plain);
                }
            }
            if rec.scopes.is_empty() {
                rec.scopes = default_api_scopes();
            }
        }

        if state.api_keys.is_empty() {
            let plain = initial_api_key.unwrap_or_else(|| format!("tws_{}", generate_token(24)));
            let prefix = make_key_prefix(&plain);
            tracing::info!(api_key_prefix = %prefix, "Initialized default API key");
            state.api_keys.push(ApiKeyRecord {
                id: uuid::Uuid::new_v4().to_string(),
                name: "Default (AniSync / *arr)".to_string(),
                key: secret_box.encrypt(&plain)?,
                key_prefix: prefix,
                scopes: default_api_scopes(),
                created_at: Utc::now(),
                last_used_at: None,
            });
        } else if let Some(env_key) = initial_api_key {
            let already = state.api_keys.iter().any(|k| {
                secret_box
                    .decrypt(&k.key)
                    .map(|plain| crate::crypto::constant_time_eq(&plain, &env_key))
                    .unwrap_or(false)
            });
            if !already {
                let prefix = make_key_prefix(&env_key);
                state.api_keys.push(ApiKeyRecord {
                    id: uuid::Uuid::new_v4().to_string(),
                    name: "Environment TWS_API_KEY".to_string(),
                    key: secret_box.encrypt(&env_key)?,
                    key_prefix: prefix,
                    scopes: default_api_scopes(),
                    created_at: Utc::now(),
                    last_used_at: None,
                });
            }
        }

        Self::write_atomic(&path, &state)?;
        let store = Self {
            path,
            secret_box,
            inner: RwLock::new(state),
        };
        Ok(store)
    }

    pub async fn trackers(&self) -> Vec<TrackerConfig> {
        self.inner.read().await.trackers.clone()
    }

    pub async fn get_tracker_by_id(&self, id: u32) -> Option<TrackerConfig> {
        self.inner
            .read()
            .await
            .trackers
            .iter()
            .find(|t| t.id == id)
            .cloned()
    }

    pub async fn update_tracker<F>(&self, id: u32, mutator: F) -> anyhow::Result<Option<TrackerConfig>>
    where
        F: FnOnce(&mut TrackerConfig, &SecretBox) -> anyhow::Result<()>,
    {
        let mut guard = self.inner.write().await;
        let Some(tracker) = guard.trackers.iter_mut().find(|t| t.id == id) else {
            return Ok(None);
        };
        mutator(tracker, &self.secret_box)?;
        let updated = tracker.clone();
        Self::write_atomic(&self.path, &guard)?;
        Ok(Some(updated))
    }

    pub async fn save_session_cookie(&self, tracker_id: u32, cookie: &str) -> anyhow::Result<()> {
        let enc = self.secret_box.encrypt(cookie)?;
        let mut guard = self.inner.write().await;
        if let Some(t) = guard.trackers.iter_mut().find(|t| t.id == tracker_id) {
            t.session_cookie_enc = Some(enc);
            t.session_updated_at = Some(Utc::now());
            Self::write_atomic(&self.path, &guard)?;
        }
        Ok(())
    }

    pub fn decrypt_opt(&self, enc: &Option<String>) -> Option<String> {
        enc.as_deref()
            .and_then(|v| self.secret_box.decrypt(v).ok())
            .filter(|s| !s.trim().is_empty())
    }

    pub async fn verify_api_key_with_scope(&self, candidate: &str, required_scope: Option<&str>) -> bool {
        let mut guard = self.inner.write().await;
        let mut matched_idx = None;
        for (idx, rec) in guard.api_keys.iter().enumerate() {
            if let Ok(plain) = self.secret_box.decrypt(&rec.key) {
                if crate::security::constant_time_secret_eq(&plain, candidate) {
                    if let Some(scope) = required_scope {
                        if !rec.scopes.iter().any(|s| s == scope || s == "*") {
                            return false;
                        }
                    }
                    matched_idx = Some(idx);
                    break;
                }
            }
        }
        if let Some(idx) = matched_idx {
            guard.api_keys[idx].last_used_at = Some(Utc::now());
            true
        } else {
            false
        }
    }

    pub async fn list_api_keys_public(&self) -> Vec<ApiKeyPublicView> {
        self.inner
            .read()
            .await
            .api_keys
            .iter()
            .map(|k| ApiKeyPublicView {
                id: k.id.clone(),
                name: k.name.clone(),
                key_prefix: k.key_prefix.clone(),
                masked_key: format!("{}••••••••••••", k.key_prefix),
                scopes: k.scopes.clone(),
                created_at: k.created_at,
                last_used_at: k.last_used_at,
            })
            .collect()
    }

    pub async fn reveal_api_key(&self, id: &str) -> Option<String> {
        let guard = self.inner.read().await;
        let rec = guard.api_keys.iter().find(|k| k.id == id)?;
        self.secret_box.decrypt(&rec.key).ok()
    }

    pub async fn first_api_key_prefix(&self) -> Option<String> {
        self.inner
            .read()
            .await
            .api_keys
            .first()
            .map(|k| format!("{}••••••••", k.key_prefix))
    }

    pub async fn create_api_key(
        &self,
        name: String,
        scopes: Option<Vec<String>>,
    ) -> anyhow::Result<(ApiKeyPublicView, String)> {
        let plain = format!("tws_{}", generate_token(24));
        let prefix = make_key_prefix(&plain);
        let allowed = ["search", "download", "read_trackers"];
        let clean_scopes: Vec<String> = scopes
            .unwrap_or_else(default_api_scopes)
            .into_iter()
            .filter(|s| allowed.contains(&s.as_str()))
            .collect();
        let final_scopes = if clean_scopes.is_empty() {
            default_api_scopes()
        } else {
            clean_scopes
        };

        let rec = ApiKeyRecord {
            id: uuid::Uuid::new_v4().to_string(),
            name: if name.trim().is_empty() {
                "API Key".to_string()
            } else {
                name.trim().chars().take(80).collect()
            },
            key: self.secret_box.encrypt(&plain)?,
            key_prefix: prefix.clone(),
            scopes: final_scopes.clone(),
            created_at: Utc::now(),
            last_used_at: None,
        };
        let view = ApiKeyPublicView {
            id: rec.id.clone(),
            name: rec.name.clone(),
            key_prefix: prefix.clone(),
            masked_key: format!("{prefix}••••••••••••"),
            scopes: final_scopes,
            created_at: rec.created_at,
            last_used_at: None,
        };
        let mut guard = self.inner.write().await;
        guard.api_keys.push(rec);
        Self::write_atomic(&self.path, &guard)?;
        Ok((view, plain))
    }

    pub async fn delete_api_key(&self, id: &str) -> anyhow::Result<bool> {
        let mut guard = self.inner.write().await;
        let before = guard.api_keys.len();
        guard.api_keys.retain(|k| k.id != id);
        let removed = guard.api_keys.len() < before;
        if removed {
            Self::write_atomic(&self.path, &guard)?;
        }
        Ok(removed)
    }

    fn write_atomic(path: &Path, state: &PersistedState) -> anyhow::Result<()> {
        let tmp = path.with_extension("json.tmp");
        let payload = serde_json::to_string_pretty(state)?;
        std::fs::write(&tmp, payload)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
}

fn make_key_prefix(plain: &str) -> String {
    plain.chars().take(10).collect()
}

pub fn default_trackers(default_timeout_secs: u64) -> Vec<TrackerConfig> {
    vec![
        TrackerConfig {
            id: 1,
            slug: "rutor".to_string(),
            name: "RuTor".to_string(),
            enabled: true,
            requires_auth: false,
            mirrors: vec![
                "https://rutor.info".to_string(),
                "https://rutor.is".to_string(),
            ],
            proxy_url: None,
            allow_insecure_tls: false,
            timeout_secs: default_timeout_secs,
            rate_limit_per_min: 30,
            username: None,
            password_enc: None,
            cookie_enc: None,
            session_cookie_enc: None,
            session_updated_at: None,
        },
        TrackerConfig {
            id: 2,
            slug: "nnmclub".to_string(),
            name: "NoNaMe Club".to_string(),
            enabled: true,
            requires_auth: false,
            mirrors: vec!["https://nnmclub.to".to_string()],
            proxy_url: None,
            allow_insecure_tls: false,
            timeout_secs: default_timeout_secs,
            rate_limit_per_min: 25,
            username: None,
            password_enc: None,
            cookie_enc: None,
            session_cookie_enc: None,
            session_updated_at: None,
        },
        TrackerConfig {
            id: 3,
            slug: "bigfangroup".to_string(),
            name: "BigFANGroup".to_string(),
            enabled: true,
            requires_auth: false,
            mirrors: vec![
                "https://bigfangroup.org".to_string(),
                "https://www.freebfg.org".to_string(),
            ],
            proxy_url: None,
            allow_insecure_tls: false,
            timeout_secs: default_timeout_secs,
            rate_limit_per_min: 25,
            username: None,
            password_enc: None,
            cookie_enc: None,
            session_cookie_enc: None,
            session_updated_at: None,
        },
        TrackerConfig {
            id: 4,
            slug: "kinozal".to_string(),
            name: "Kinozal (M)".to_string(),
            enabled: false,
            requires_auth: true,
            mirrors: vec![
                "https://kinozal.me".to_string(),
                "https://kinozal.guru".to_string(),
            ],
            proxy_url: None,
            allow_insecure_tls: false,
            timeout_secs: default_timeout_secs,
            rate_limit_per_min: 20,
            username: None,
            password_enc: None,
            cookie_enc: None,
            session_cookie_enc: None,
            session_updated_at: None,
        },
        TrackerConfig {
            id: 5,
            slug: "rutracker".to_string(),
            name: "RuTracker.org".to_string(),
            enabled: false,
            requires_auth: true,
            mirrors: vec![
                "https://rutracker.org".to_string(),
                "https://rutracker.net".to_string(),
            ],
            proxy_url: None,
            allow_insecure_tls: false,
            timeout_secs: default_timeout_secs,
            rate_limit_per_min: 20,
            username: None,
            password_enc: None,
            cookie_enc: None,
            session_cookie_enc: None,
            session_updated_at: None,
        },
        TrackerConfig {
            id: 6,
            slug: "selezen".to_string(),
            name: "seleZen".to_string(),
            enabled: false,
            requires_auth: true,
            mirrors: vec![
                "https://use.selezen.club".to_string(),
                "https://s1.selezen.club".to_string(),
            ],
            proxy_url: None,
            allow_insecure_tls: false,
            timeout_secs: default_timeout_secs,
            rate_limit_per_min: 20,
            username: None,
            password_enc: None,
            cookie_enc: None,
            session_cookie_enc: None,
            session_updated_at: None,
        },
        TrackerConfig {
            id: 7,
            slug: "riperam".to_string(),
            name: "RiperAM".to_string(),
            enabled: false,
            requires_auth: true,
            mirrors: vec!["https://riperam.org".to_string()],
            proxy_url: None,
            allow_insecure_tls: false,
            timeout_secs: default_timeout_secs,
            rate_limit_per_min: 20,
            username: None,
            password_enc: None,
            cookie_enc: None,
            session_cookie_enc: None,
            session_updated_at: None,
        },
        TrackerConfig {
            id: 8,
            slug: "torrentby".to_string(),
            name: "torrent.by".to_string(),
            enabled: true,
            requires_auth: false,
            mirrors: vec![
                "https://torrent.by".to_string(),
                "http://torrent.by".to_string(),
            ],
            proxy_url: None,
            allow_insecure_tls: true,
            timeout_secs: default_timeout_secs,
            rate_limit_per_min: 12,
            username: None,
            password_enc: None,
            cookie_enc: None,
            session_cookie_enc: None,
            session_updated_at: None,
        },
    ]
}
