use std::collections::HashMap;
use std::path::{Path, PathBuf};
use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};
use tokio::sync::RwLock;

use crate::crypto::{generate_token, SecretBox};
use crate::models::{
    default_api_scopes, ApiKeyPublicView, ApiKeyRecord, AutoTestConfig, PersistedState,
    TrackerConfig, WebhookPublicView, WebhookRecord,
};

#[derive(Debug, Clone)]
struct CachedKeyMeta {
    id: String,
    scopes: Vec<String>,
}

pub struct StateStore {
    path: PathBuf,
    secret_box: SecretBox,
    inner: RwLock<PersistedState>,
    /// In-memory SHA-256 индекс активных API-ключей для O(1) проверки без write-lock и AES-расшифровки
    key_index: RwLock<HashMap<[u8; 32], CachedKeyMeta>>,
    /// Отдельный лёгкий словарь последнего использования (не блокирует `PersistedState`)
    key_last_used: RwLock<HashMap<String, DateTime<Utc>>>,
}

impl StateStore {
    pub fn load_or_init(
        data_dir: &Path,
        master_key: &str,
        initial_api_key: Option<String>,
        default_timeout_secs: u64,
        extra_trackers: Vec<TrackerConfig>,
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
                webhooks: Vec::new(),
                auto_test: None,
            }
        };

        // Гарантируем, что все 8 встроенных трекеров присутствуют
        for def in default_trackers(default_timeout_secs) {
            if !state.trackers.iter().any(|t| t.slug == def.slug) {
                state.trackers.push(def);
            }
        }
        // Регистрируем декларативные YAML-трекеры (если их ещё нет в state.json)
        for extra in extra_trackers {
            if !state
                .trackers
                .iter()
                .any(|t| t.slug == extra.slug || t.id == extra.id)
            {
                state.trackers.push(extra);
            }
        }
        state.trackers.sort_by_key(|t| t.id);

        // Миграция старых plaintext API-ключей в зашифрованный формат `enc:v1:...`
        for rec in &mut state.api_keys {
            if !rec.key.starts_with("enc:v1:") {
                let plain = rec.key.clone();
                rec.key_prefix = make_key_prefix(&plain);
                rec.key = secret_box.encrypt(&plain)?;
            } else if rec.key_prefix.is_empty()
                && let Ok(plain) = secret_box.decrypt(&rec.key) {
                    rec.key_prefix = make_key_prefix(&plain);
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
        let (index, last_used) = build_key_index(&state.api_keys, &secret_box);
        let store = Self {
            path,
            secret_box,
            inner: RwLock::new(state),
            key_index: RwLock::new(index),
            key_last_used: RwLock::new(last_used),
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
        self.save_session_cookie_with_ua(tracker_id, cookie, None)
            .await
    }

    /// Сохраняет сессионные cookies и (опционально) User-Agent от внешнего шлюза,
    /// чтобы `cf_clearance` и аналогичные cookies продолжали работать в прямых HTTP-запросах.
    pub async fn save_session_cookie_with_ua(
        &self,
        tracker_id: u32,
        cookie: &str,
        user_agent: Option<&str>,
    ) -> anyhow::Result<()> {
        let enc = self.secret_box.encrypt(cookie)?;
        let mut guard = self.inner.write().await;
        if let Some(t) = guard.trackers.iter_mut().find(|t| t.id == tracker_id) {
            t.session_cookie_enc = Some(enc);
            if let Some(ua) = user_agent.map(str::trim).filter(|s| !s.is_empty()) {
                t.session_user_agent = Some(ua.to_string());
            }
            t.session_updated_at = Some(Utc::now());
            Self::write_atomic(&self.path, &guard)?;
        }
        Ok(())
    }

    pub async fn clear_session_cookie(&self, tracker_id: u32) -> anyhow::Result<()> {
        let mut guard = self.inner.write().await;
        if let Some(t) = guard.trackers.iter_mut().find(|t| t.id == tracker_id)
            && (t.session_cookie_enc.is_some() || t.session_user_agent.is_some())
        {
            t.session_cookie_enc = None;
            t.session_user_agent = None;
            t.session_updated_at = None;
            Self::write_atomic(&self.path, &guard)?;
        }
        Ok(())
    }

    pub fn decrypt_opt(&self, enc: &Option<String>) -> Option<String> {
        enc.as_deref()
            .and_then(|v| self.secret_box.decrypt(v).ok())
            .filter(|s| !s.trim().is_empty())
    }

    /// O(1) проверка API-ключа через in-memory SHA-256 индекс без захвата write-lock на PersistedState.
    pub async fn verify_api_key_with_scope(&self, candidate: &str, required_scope: Option<&str>) -> bool {
        if candidate.is_empty() {
            return false;
        }
        let digest = sha256_bytes(candidate);
        let matched_id = {
            let index = self.key_index.read().await;
            let Some(meta) = index.get(&digest) else {
                return false;
            };
            if let Some(scope) = required_scope
                && !meta.scopes.iter().any(|s| s == scope || s == "*") {
                    return false;
                }
            meta.id.clone()
        };

        // Обновляем статистику последнего использования только раз в >= 15с, чтобы избегать contention
        let now = Utc::now();
        let should_update = {
            let guard = self.key_last_used.read().await;
            guard
                .get(&matched_id)
                .map(|prev| (now - *prev).num_seconds() >= 15)
                .unwrap_or(true)
        };
        if should_update {
            self.key_last_used.write().await.insert(matched_id, now);
        }
        true
    }

    pub async fn list_api_keys_public(&self) -> Vec<ApiKeyPublicView> {
        let last_used = self.key_last_used.read().await;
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
                last_used_at: last_used.get(&k.id).copied().or(k.last_used_at),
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
            scopes: final_scopes.clone(),
            created_at: rec.created_at,
            last_used_at: None,
        };
        let digest = sha256_bytes(&plain);
        let meta = CachedKeyMeta {
            id: rec.id.clone(),
            scopes: final_scopes,
        };
        {
            let mut guard = self.inner.write().await;
            guard.api_keys.push(rec);
            Self::write_atomic(&self.path, &guard)?;
        }
        self.key_index.write().await.insert(digest, meta);
        Ok((view, plain))
    }

    pub async fn delete_api_key(&self, id: &str) -> anyhow::Result<bool> {
        let removed = {
            let mut guard = self.inner.write().await;
            let before = guard.api_keys.len();
            guard.api_keys.retain(|k| k.id != id);
            let removed = guard.api_keys.len() < before;
            if removed {
                Self::write_atomic(&self.path, &guard)?;
            }
            removed
        };
        if removed {
            self.key_index.write().await.retain(|_, meta| meta.id != id);
            self.key_last_used.write().await.remove(id);
        }
        Ok(removed)
    }

    pub async fn upsert_declarative_tracker(&self, cfg: TrackerConfig) -> anyhow::Result<TrackerConfig> {
        let mut guard = self.inner.write().await;
        if let Some(existing) = guard.trackers.iter_mut().find(|t| t.slug == cfg.slug) {
            existing.name = cfg.name;
            existing.mirrors = cfg.mirrors;
            existing.requires_auth = cfg.requires_auth;
            existing.allow_insecure_tls = cfg.allow_insecure_tls;
            existing.timeout_secs = cfg.timeout_secs;
            existing.rate_limit_per_min = cfg.rate_limit_per_min;
            let updated = existing.clone();
            Self::write_atomic(&self.path, &guard)?;
            return Ok(updated);
        }
        guard.trackers.push(cfg.clone());
        guard.trackers.sort_by_key(|t| t.id);
        Self::write_atomic(&self.path, &guard)?;
        Ok(cfg)
    }

    pub async fn remove_tracker_by_slug(&self, slug: &str) -> anyhow::Result<bool> {
        let mut guard = self.inner.write().await;
        let before = guard.trackers.len();
        guard.trackers.retain(|t| !t.slug.eq_ignore_ascii_case(slug));
        let removed = guard.trackers.len() < before;
        if removed {
            Self::write_atomic(&self.path, &guard)?;
        }
        Ok(removed)
    }

    pub async fn webhooks(&self) -> Vec<WebhookRecord> {
        self.inner.read().await.webhooks.clone()
    }

    /// Синхронное чтение списка вебхуков для выделенного OS-потока `tws-history-writer`.
    pub fn webhooks_blocking(&self) -> Vec<WebhookRecord> {
        self.inner.blocking_read().webhooks.clone()
    }

    pub async fn auto_test_config(&self, fallback: AutoTestConfig) -> AutoTestConfig {
        self.inner
            .read()
            .await
            .auto_test
            .clone()
            .unwrap_or(fallback)
            .sanitized()
    }

    pub async fn save_auto_test_config(&self, cfg: AutoTestConfig) -> anyhow::Result<AutoTestConfig> {
        let clean = cfg.sanitized();
        let mut guard = self.inner.write().await;
        guard.auto_test = Some(clean.clone());
        Self::write_atomic(&self.path, &guard)?;
        Ok(clean)
    }

    pub async fn get_webhook_by_id(&self, id: &str) -> Option<WebhookRecord> {
        self.inner
            .read()
            .await
            .webhooks
            .iter()
            .find(|w| w.id == id)
            .cloned()
    }

    pub async fn list_webhooks_public(&self) -> Vec<WebhookPublicView> {
        self.inner
            .read()
            .await
            .webhooks
            .iter()
            .map(webhook_to_public)
            .collect()
    }

    pub async fn create_webhook(
        &self,
        name: String,
        url: String,
        events: Vec<String>,
        query_filter: Option<String>,
        secret: Option<String>,
    ) -> anyhow::Result<WebhookPublicView> {
        let secret_enc = match secret.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(s) => Some(self.secret_box.encrypt(s)?),
            None => None,
        };
        let clean_events: Vec<String> = if events.is_empty() {
            vec![
                "release.created".to_string(),
                "release.episodes_added".to_string(),
                "release.updated".to_string(),
            ]
        } else {
            events
        };
        let rec = WebhookRecord {
            id: uuid::Uuid::new_v4().to_string(),
            name: if name.trim().is_empty() {
                "Webhook".to_string()
            } else {
                name.trim().chars().take(80).collect()
            },
            url,
            enabled: true,
            events: clean_events,
            query_filter: query_filter
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            secret_enc,
            created_at: Utc::now(),
            last_delivery_at: None,
            last_status: None,
        };
        let view = webhook_to_public(&rec);
        let mut guard = self.inner.write().await;
        guard.webhooks.push(rec);
        Self::write_atomic(&self.path, &guard)?;
        Ok(view)
    }

    pub async fn toggle_webhook(&self, id: &str, enabled: bool) -> anyhow::Result<Option<WebhookPublicView>> {
        let mut guard = self.inner.write().await;
        let Some(rec) = guard.webhooks.iter_mut().find(|w| w.id == id) else {
            return Ok(None);
        };
        rec.enabled = enabled;
        let view = webhook_to_public(rec);
        Self::write_atomic(&self.path, &guard)?;
        Ok(Some(view))
    }

    pub async fn delete_webhook(&self, id: &str) -> anyhow::Result<bool> {
        let mut guard = self.inner.write().await;
        let before = guard.webhooks.len();
        guard.webhooks.retain(|w| w.id != id);
        let removed = guard.webhooks.len() < before;
        if removed {
            Self::write_atomic(&self.path, &guard)?;
        }
        Ok(removed)
    }

    pub async fn record_webhook_delivery(&self, id: &str, status: &str) -> anyhow::Result<()> {
        let mut guard = self.inner.write().await;
        if let Some(rec) = guard.webhooks.iter_mut().find(|w| w.id == id) {
            rec.last_delivery_at = Some(Utc::now());
            rec.last_status = Some(status.chars().take(120).collect());
            Self::write_atomic(&self.path, &guard)?;
        }
        Ok(())
    }

    fn write_atomic(path: &Path, state: &PersistedState) -> anyhow::Result<()> {
        let tmp = path.with_extension("json.tmp");
        let payload = serde_json::to_string_pretty(state)?;
        std::fs::write(&tmp, payload)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
}

fn sha256_bytes(input: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hasher.finalize().into()
}

fn build_key_index(
    records: &[ApiKeyRecord],
    secret_box: &SecretBox,
) -> (HashMap<[u8; 32], CachedKeyMeta>, HashMap<String, DateTime<Utc>>) {
    let mut index = HashMap::with_capacity(records.len());
    let mut last_used = HashMap::new();
    for rec in records {
        if let Ok(plain) = secret_box.decrypt(&rec.key) {
            index.insert(
                sha256_bytes(&plain),
                CachedKeyMeta {
                    id: rec.id.clone(),
                    scopes: rec.scopes.clone(),
                },
            );
        }
        if let Some(ts) = rec.last_used_at {
            last_used.insert(rec.id.clone(), ts);
        }
    }
    (index, last_used)
}

fn webhook_to_public(w: &WebhookRecord) -> WebhookPublicView {
    WebhookPublicView {
        id: w.id.clone(),
        name: w.name.clone(),
        url: w.url.clone(),
        enabled: w.enabled,
        events: w.events.clone(),
        query_filter: w.query_filter.clone(),
        has_secret: w.secret_enc.is_some(),
        created_at: w.created_at,
        last_delivery_at: w.last_delivery_at,
        last_status: w.last_status.clone(),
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
            feed_interval_secs: None,
            external_gateway_url: None,
            external_gateway_token_enc: None,
            username: None,
            password_enc: None,
            cookie_enc: None,
            session_cookie_enc: None,
            session_user_agent: None,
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
            feed_interval_secs: None,
            external_gateway_url: None,
            external_gateway_token_enc: None,
            username: None,
            password_enc: None,
            cookie_enc: None,
            session_cookie_enc: None,
            session_user_agent: None,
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
            feed_interval_secs: None,
            external_gateway_url: None,
            external_gateway_token_enc: None,
            username: None,
            password_enc: None,
            cookie_enc: None,
            session_cookie_enc: None,
            session_user_agent: None,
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
            feed_interval_secs: None,
            external_gateway_url: None,
            external_gateway_token_enc: None,
            username: None,
            password_enc: None,
            cookie_enc: None,
            session_cookie_enc: None,
            session_user_agent: None,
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
            feed_interval_secs: None,
            external_gateway_url: None,
            external_gateway_token_enc: None,
            username: None,
            password_enc: None,
            cookie_enc: None,
            session_cookie_enc: None,
            session_user_agent: None,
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
            feed_interval_secs: None,
            external_gateway_url: None,
            external_gateway_token_enc: None,
            username: None,
            password_enc: None,
            cookie_enc: None,
            session_cookie_enc: None,
            session_user_agent: None,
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
            feed_interval_secs: None,
            external_gateway_url: None,
            external_gateway_token_enc: None,
            username: None,
            password_enc: None,
            cookie_enc: None,
            session_cookie_enc: None,
            session_user_agent: None,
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
            feed_interval_secs: None,
            external_gateway_url: None,
            external_gateway_token_enc: None,
            username: None,
            password_enc: None,
            cookie_enc: None,
            session_cookie_enc: None,
            session_user_agent: None,
            session_updated_at: None,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn api_key_hash_index_verifies_scopes_and_updates_on_create_delete() {
        let dir = std::env::temp_dir().join(format!("tws_store_test_{}", uuid::Uuid::new_v4()));
        let store = StateStore::load_or_init(
            &dir,
            "super-secret-master-key-for-unit-test",
            Some("tws_initial_test_key_12345".to_string()),
            12,
            Vec::new(),
        )
        .unwrap();

        assert!(store.verify_api_key_with_scope("tws_initial_test_key_12345", Some("search")).await);
        assert!(!store.verify_api_key_with_scope("tws_wrong_key", Some("search")).await);

        let (view, raw) = store
            .create_api_key("Read Only".to_string(), Some(vec!["read_trackers".to_string()]))
            .await
            .unwrap();
        assert!(store.verify_api_key_with_scope(&raw, Some("read_trackers")).await);
        assert!(!store.verify_api_key_with_scope(&raw, Some("download")).await);

        assert!(store.delete_api_key(&view.id).await.unwrap());
        assert!(!store.verify_api_key_with_scope(&raw, Some("read_trackers")).await);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
