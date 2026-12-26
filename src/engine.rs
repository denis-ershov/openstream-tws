use std::collections::{HashMap, VecDeque};
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Utc;
use governor::{clock::DefaultClock, state::InMemoryState, state::NotKeyed, Quota, RateLimiter};
use moka::future::Cache;
use tokio::sync::{broadcast, Mutex, RwLock};

use crate::models::{
    DownloadArtifact, LogEntry, SearchOutcome, SearchRequest, TrackerConfig,
    TrackerHealthSnapshot, TrackerRelease, TrackerSearchDiagnostic,
};
use crate::storage::StateStore;
use crate::trackers::{
    adapter_for_slug, build_http_client, ensure_allowed_download_host, TrackerAuthContext,
};

type DirectLimiter = RateLimiter<NotKeyed, InMemoryState, DefaultClock>;

const CIRCUIT_BREAKER_THRESHOLD: u32 = 4;
const CIRCUIT_BREAKER_COOLDOWN: Duration = Duration::from_secs(90);
const LOG_RING_CAPACITY: usize = 300;

struct CircuitState {
    health: TrackerHealthSnapshot,
    opened_until: Option<Instant>,
}

pub struct SearchEngine {
    store: Arc<StateStore>,
    cache: Cache<String, SearchOutcome>,
    inflight: Mutex<HashMap<String, broadcast::Sender<SearchOutcome>>>,
    circuits: RwLock<HashMap<u32, CircuitState>>,
    limiters: RwLock<HashMap<u32, (u32, Arc<DirectLimiter>)>>,
    logs: RwLock<VecDeque<LogEntry>>,
    started_at: chrono::DateTime<Utc>,
}

impl SearchEngine {
    pub fn new(store: Arc<StateStore>, cache_ttl_secs: u64) -> Self {
        let cache = Cache::builder()
            .max_capacity(1_000)
            .time_to_live(Duration::from_secs(cache_ttl_secs.max(10)))
            .build();
        Self {
            store,
            cache,
            inflight: Mutex::new(HashMap::new()),
            circuits: RwLock::new(HashMap::new()),
            limiters: RwLock::new(HashMap::new()),
            logs: RwLock::new(VecDeque::with_capacity(LOG_RING_CAPACITY)),
            started_at: Utc::now(),
        }
    }

    pub fn started_at(&self) -> chrono::DateTime<Utc> {
        self.started_at
    }

    pub async fn push_log(&self, level: &str, target: &str, message: impl Into<String>) {
        let msg = message.into();
        match level {
            "error" => tracing::error!(target = target, "{msg}"),
            "warn" => tracing::warn!(target = target, "{msg}"),
            _ => tracing::info!(target = target, "{msg}"),
        }
        let mut guard = self.logs.write().await;
        if guard.len() >= LOG_RING_CAPACITY {
            guard.pop_front();
        }
        guard.push_back(LogEntry {
            timestamp: Utc::now(),
            level: level.to_string(),
            target: target.to_string(),
            message: msg,
        });
    }

    pub async fn recent_logs(&self, limit: usize) -> Vec<LogEntry> {
        let guard = self.logs.read().await;
        guard.iter().rev().take(limit.min(LOG_RING_CAPACITY)).cloned().collect()
    }

    pub async fn clear_cache(&self) {
        self.cache.invalidate_all();
        self.cache.run_pending_tasks().await;
        self.push_log("info", "cache", "Search cache cleared manually").await;
    }

    pub fn cache_entry_count(&self) -> u64 {
        self.cache.entry_count()
    }

    pub async fn health_for(&self, tracker: &TrackerConfig) -> TrackerHealthSnapshot {
        if !tracker.enabled {
            return TrackerHealthSnapshot {
                status: "disabled".to_string(),
                ..Default::default()
            };
        }
        let guard = self.circuits.read().await;
        if let Some(st) = guard.get(&tracker.id) {
            let mut snap = st.health.clone();
            if let Some(until) = st.opened_until {
                if Instant::now() < until {
                    snap.status = "circuit_open".to_string();
                }
            }
            snap
        } else {
            TrackerHealthSnapshot {
                status: "unknown".to_string(),
                active_mirror: tracker.mirrors.first().cloned(),
                ..Default::default()
            }
        }
    }

    pub async fn reset_circuit(&self, tracker_id: u32) {
        let mut guard = self.circuits.write().await;
        if let Some(st) = guard.get_mut(&tracker_id) {
            st.opened_until = None;
            st.health.consecutive_failures = 0;
            st.health.status = "unknown".to_string();
        }
    }

    pub async fn search(self: &Arc<Self>, req: SearchRequest) -> SearchOutcome {
        let started = Instant::now();
        let cache_key = build_cache_key(&req);

        if !req.bypass_cache {
            if let Some(mut cached) = self.cache.get(&cache_key).await {
                cached.from_cache = true;
                cached.total_latency_ms = started.elapsed().as_millis() as u64;
                return cached;
            }
        }

        // Singleflight: объединяем одновременные одинаковые запросы
        let maybe_rx = {
            let mut map = self.inflight.lock().await;
            if let Some(tx) = map.get(&cache_key) {
                Some(tx.subscribe())
            } else {
                let (tx, _rx) = broadcast::channel(1);
                map.insert(cache_key.clone(), tx);
                None
            }
        };

        if let Some(mut rx) = maybe_rx {
            if let Ok(mut shared) = rx.recv().await {
                shared.from_cache = true;
                shared.total_latency_ms = started.elapsed().as_millis() as u64;
                return shared;
            }
        }

        let outcome = self.execute_parallel_search(&req, started).await;
        if !outcome.releases.is_empty() && !req.bypass_cache {
            self.cache.insert(cache_key.clone(), outcome.clone()).await;
        }

        let tx = self.inflight.lock().await.remove(&cache_key);
        if let Some(tx) = tx {
            let _ = tx.send(outcome.clone());
        }

        outcome
    }

    async fn execute_parallel_search(
        self: &Arc<Self>,
        req: &SearchRequest,
        started: Instant,
    ) -> SearchOutcome {
        let all_trackers = self.store.trackers().await;
        let selected: Vec<TrackerConfig> = all_trackers
            .into_iter()
            .filter(|t| {
                if let Some(ref ids) = req.indexer_ids {
                    ids.contains(&t.id)
                } else {
                    t.enabled
                }
            })
            .collect();

        let mut handles = Vec::with_capacity(selected.len());
        for tracker in selected {
            let engine = Arc::clone(self);
            let req_clone = req.clone();
            handles.push(tokio::spawn(async move {
                engine.search_single_tracker(tracker, &req_clone).await
            }));
        }

        let mut releases = Vec::new();
        let mut diagnostics = Vec::new();
        for handle in handles {
            if let Ok((mut items, diag)) = handle.await {
                releases.append(&mut items);
                diagnostics.push(diag);
            }
        }

        releases.sort_by(|a, b| {
            b.seeders
                .unwrap_or(0)
                .cmp(&a.seeders.unwrap_or(0))
                .then_with(|| b.size.unwrap_or(0).cmp(&a.size.unwrap_or(0)))
        });
        if req.limit > 0 && releases.len() > req.limit {
            releases.truncate(req.limit);
        }

        SearchOutcome {
            releases,
            diagnostics,
            from_cache: false,
            total_latency_ms: started.elapsed().as_millis() as u64,
        }
    }

    async fn search_single_tracker(
        &self,
        tracker: TrackerConfig,
        req: &SearchRequest,
    ) -> (Vec<TrackerRelease>, TrackerSearchDiagnostic) {
        let started = Instant::now();

        // Circuit breaker check
        if !req.bypass_cache && self.is_circuit_open(tracker.id).await {
            return (
                Vec::new(),
                TrackerSearchDiagnostic {
                    indexer_id: tracker.id,
                    slug: tracker.slug,
                    name: tracker.name,
                    ok: false,
                    latency_ms: 0,
                    count: 0,
                    error: Some("Circuit breaker open (temporary cooldown)".to_string()),
                    mirror: None,
                },
            );
        }

        let Some(adapter) = adapter_for_slug(&tracker.slug) else {
            return (
                Vec::new(),
                TrackerSearchDiagnostic {
                    indexer_id: tracker.id,
                    slug: tracker.slug,
                    name: tracker.name,
                    ok: false,
                    latency_ms: 0,
                    count: 0,
                    error: Some("No adapter registered".to_string()),
                    mirror: None,
                },
            );
        };

        // Per-tracker rate limiting
        self.acquire_rate_limit(tracker.id, tracker.rate_limit_per_min).await;

        let client = match build_http_client(&tracker) {
            Ok(c) => c,
            Err(err) => {
                let msg = format!("HTTP client error: {err}");
                self.record_failure(tracker.id, &msg, None).await;
                return (
                    Vec::new(),
                    TrackerSearchDiagnostic {
                        indexer_id: tracker.id,
                        slug: tracker.slug,
                        name: tracker.name,
                        ok: false,
                        latency_ms: started.elapsed().as_millis() as u64,
                        count: 0,
                        error: Some(msg),
                        mirror: None,
                    },
                );
            }
        };

        let mut auth = self.build_auth_context(&tracker);
        let mut last_err = String::from("No mirrors configured");

        for mirror in &tracker.mirrors {
            // Если трекер требует авторизацию и куки ещё нет — логинимся один раз и сохраняем сессию
            if tracker.requires_auth && auth.cookie.is_none() && auth.username.is_some() && auth.password.is_some() {
                if let Ok(Some(cookie)) = adapter.login(&client, mirror, &auth).await {
                    auth.cookie = Some(cookie.clone());
                    let _ = self.store.save_session_cookie(tracker.id, &cookie).await;
                }
            }

            match adapter.search(&client, mirror, &tracker, &auth, req).await {
                Ok(items) => {
                    let latency = started.elapsed().as_millis() as u64;
                    self.record_success(tracker.id, latency, mirror).await;
                    return (
                        items.clone(),
                        TrackerSearchDiagnostic {
                            indexer_id: tracker.id,
                            slug: tracker.slug,
                            name: tracker.name,
                            ok: true,
                            latency_ms: latency,
                            count: items.len(),
                            error: None,
                            mirror: Some(mirror.clone()),
                        },
                    );
                }
                Err(err) => {
                    let msg = err.to_string();
                    // Не перезатираем содержательную ошибку (напр. капчу) сетевой ошибкой резервного зеркала
                    if last_err == "No mirrors configured" || !last_err.contains("капч") {
                        last_err = msg;
                    }
                }
            }
        }

        let latency = started.elapsed().as_millis() as u64;
        self.record_failure(tracker.id, &last_err, tracker.mirrors.first().map(String::as_str))
            .await;
        self.push_log(
            "warn",
            &tracker.slug,
            format!("Search failed ({}ms): {}", latency, last_err),
        )
        .await;

        (
            Vec::new(),
            TrackerSearchDiagnostic {
                indexer_id: tracker.id,
                slug: tracker.slug,
                name: tracker.name,
                ok: false,
                latency_ms: latency,
                count: 0,
                error: Some(last_err),
                mirror: tracker.mirrors.first().cloned(),
            },
        )
    }

    pub async fn relogin_tracker(&self, tracker_id: u32) -> anyhow::Result<String> {
        let tracker = self
            .store
            .get_tracker_by_id(tracker_id)
            .await
            .ok_or_else(|| anyhow::anyhow!("Tracker not found"))?;
        let adapter = adapter_for_slug(&tracker.slug)
            .ok_or_else(|| anyhow::anyhow!("Adapter not found"))?;
        let client = build_http_client(&tracker)?;
        let auth = self.build_auth_context(&tracker);

        let mut last_err = anyhow::anyhow!("No mirrors configured");
        for mirror in &tracker.mirrors {
            match adapter.login(&client, mirror, &auth).await {
                Ok(Some(cookie)) => {
                    self.store.save_session_cookie(tracker.id, &cookie).await?;
                    self.reset_circuit(tracker.id).await;
                    self.push_log("info", &tracker.slug, format!("Relogin OK via {mirror}")).await;
                    return Ok(mirror.clone());
                }
                Ok(None) => {
                    self.reset_circuit(tracker.id).await;
                    return Ok(mirror.clone());
                }
                Err(err) => last_err = err,
            }
        }
        Err(last_err)
    }

    pub async fn download(
        &self,
        indexer_id: u32,
        target: &str,
    ) -> anyhow::Result<DownloadArtifact> {
        let tracker = self
            .store
            .get_tracker_by_id(indexer_id)
            .await
            .ok_or_else(|| anyhow::anyhow!("Tracker {indexer_id} not found"))?;
        ensure_allowed_download_host(target, &tracker.mirrors)?;

        let adapter = adapter_for_slug(&tracker.slug)
            .ok_or_else(|| anyhow::anyhow!("Adapter not found"))?;
        let client = build_http_client(&tracker)?;
        let auth = self.build_auth_context(&tracker);
        let base = tracker
            .mirrors
            .first()
            .map(String::as_str)
            .unwrap_or("https://localhost");

        adapter.download(&client, base, &auth, target).await
    }

    fn build_auth_context(&self, tracker: &TrackerConfig) -> TrackerAuthContext {
        let manual_cookie = self.store.decrypt_opt(&tracker.cookie_enc);
        let session_cookie = self.store.decrypt_opt(&tracker.session_cookie_enc);
        TrackerAuthContext {
            username: tracker.username.clone(),
            password: self.store.decrypt_opt(&tracker.password_enc),
            cookie: manual_cookie.or(session_cookie),
        }
    }

    async fn is_circuit_open(&self, tracker_id: u32) -> bool {
        let guard = self.circuits.read().await;
        if let Some(st) = guard.get(&tracker_id) {
            if let Some(until) = st.opened_until {
                return Instant::now() < until;
            }
        }
        false
    }

    async fn record_success(&self, tracker_id: u32, latency_ms: u64, mirror: &str) {
        let mut guard = self.circuits.write().await;
        let st = guard.entry(tracker_id).or_insert_with(|| CircuitState {
            health: TrackerHealthSnapshot::default(),
            opened_until: None,
        });
        st.opened_until = None;
        st.health.status = "ok".to_string();
        st.health.last_ok_at = Some(Utc::now());
        st.health.last_latency_ms = Some(latency_ms);
        st.health.consecutive_failures = 0;
        st.health.last_error = None;
        st.health.active_mirror = Some(mirror.to_string());
    }

    async fn record_failure(&self, tracker_id: u32, err: &str, mirror: Option<&str>) {
        let mut guard = self.circuits.write().await;
        let st = guard.entry(tracker_id).or_insert_with(|| CircuitState {
            health: TrackerHealthSnapshot::default(),
            opened_until: None,
        });
        st.health.consecutive_failures += 1;
        st.health.last_error_at = Some(Utc::now());
        st.health.last_error = Some(err.to_string());
        if let Some(m) = mirror {
            st.health.active_mirror = Some(m.to_string());
        }
        if st.health.consecutive_failures >= CIRCUIT_BREAKER_THRESHOLD {
            st.opened_until = Some(Instant::now() + CIRCUIT_BREAKER_COOLDOWN);
            st.health.status = "circuit_open".to_string();
        } else {
            st.health.status = "degraded".to_string();
        }
    }

    async fn acquire_rate_limit(&self, tracker_id: u32, rpm: u32) {
        let rpm_safe = rpm.clamp(5, 300);
        let limiter = {
            let read = self.limiters.read().await;
            read.get(&tracker_id)
                .filter(|(cached_rpm, _)| *cached_rpm == rpm_safe)
                .map(|(_, l)| Arc::clone(l))
        };
        let limiter = match limiter {
            Some(l) => l,
            None => {
                let quota = Quota::per_minute(NonZeroU32::new(rpm_safe).unwrap());
                let new_lim = Arc::new(RateLimiter::direct(quota));
                self.limiters
                    .write()
                    .await
                    .insert(tracker_id, (rpm_safe, Arc::clone(&new_lim)));
                new_lim
            }
        };
        limiter.until_ready().await;
    }
}

fn build_cache_key(req: &SearchRequest) -> String {
    let mut ids = req.indexer_ids.clone().unwrap_or_default();
    ids.sort_unstable();
    format!(
        "q={}|imdb={}|ids={:?}",
        req.query.trim().to_ascii_lowercase(),
        req.imdb_id.as_deref().unwrap_or(""),
        ids
    )
}
