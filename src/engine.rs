use std::collections::{HashMap, VecDeque};
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex, RwLock as StdRwLock};
use std::time::{Duration, Instant};

use chrono::Utc;
use governor::{Quota, RateLimiter, clock::DefaultClock, state::InMemoryState, state::NotKeyed};
use moka::future::Cache;
use tokio::sync::{Mutex, RwLock, Semaphore, broadcast, mpsc};
use tokio::task::JoinSet;

use crate::history::{ReleaseHistoryStore, normalize_listing_guid};
use crate::models::{
    DownloadArtifact, LogEntry, SearchOutcome, SearchRequest, TrackerCapabilities, TrackerConfig,
    TrackerHealthSnapshot, TrackerRelease, TrackerSearchDiagnostic,
};
use crate::storage::StateStore;
use crate::trackers::declarative::DeclarativeTrackerSpec;
use crate::trackers::{
    TrackerAdapter, TrackerAuthContext, adapter_for_slug, capabilities_for_slug,
    clearance_cookie_pair, ensure_allowed_download_host, merge_cookie_headers,
};
use crate::transport::gateway::{GatewayMethod, send_via_gateway};
use crate::transport::{
    AccessState, ClientPool, TrackerDiagnosticReport, TransportError,
    diagnose_tracker as run_tracker_diagnosis,
};
use crate::webhooks::WebhookDispatcher;

/// Результат инкрементального catch-up опроса одного трекера в Feed Engine.
#[derive(Debug, Clone)]
pub struct FeedCatchupResult {
    pub releases: Vec<TrackerRelease>,
    pub diagnostic: TrackerSearchDiagnostic,
    pub pages_scanned: u32,
    pub gap_detected: bool,
}

/// Событие потокового SSE-поиска (`GET /api/tws/v1/search/stream`).
#[derive(Debug, Clone)]
pub enum StreamSearchEvent {
    Tracker {
        diagnostic: TrackerSearchDiagnostic,
        releases: Vec<TrackerRelease>,
    },
    Done {
        partial: bool,
        total_latency_ms: u64,
    },
}

type DirectLimiter = RateLimiter<NotKeyed, InMemoryState, DefaultClock>;

const CIRCUIT_BREAKER_THRESHOLD: u32 = 4;
const CIRCUIT_BREAKER_COOLDOWN: Duration = Duration::from_secs(90);
const MANUAL_ATTENTION_COOLDOWN: Duration = Duration::from_secs(180);
const LOG_RING_CAPACITY: usize = 300;
const HISTORY_QUEUE_CAPACITY: usize = 64;

struct CircuitState {
    health: TrackerHealthSnapshot,
    opened_until: Option<Instant>,
    latency_sum_ms: u64,
    latency_samples: u64,
}

/// RAII-гард для cancellation-safe Singleflight:
/// даже если ведущая задача будет отменена (обрыв HTTP-соединения),
/// ключ гарантированно удалится из `inflight`, а ожидающие задачи получат `Closed` вместо вечного зависания.
struct InflightGuard {
    inflight: Arc<StdMutex<HashMap<String, broadcast::Sender<SearchOutcome>>>>,
    key: String,
    completed: bool,
}

impl InflightGuard {
    fn complete(mut self, outcome: SearchOutcome) {
        self.completed = true;
        let tx = {
            let mut map = self.inflight.lock().unwrap_or_else(|e| e.into_inner());
            map.remove(&self.key)
        };
        if let Some(tx) = tx {
            let _ = tx.send(outcome);
        }
    }
}

impl Drop for InflightGuard {
    fn drop(&mut self) {
        if !self.completed {
            let mut map = self.inflight.lock().unwrap_or_else(|e| e.into_inner());
            map.remove(&self.key);
        }
    }
}

pub struct SearchEngine {
    store: Arc<StateStore>,
    history_tx: mpsc::Sender<Vec<TrackerRelease>>,
    history_dropped_batches: AtomicU64,
    declarative_specs: StdRwLock<HashMap<String, DeclarativeTrackerSpec>>,
    cache: Cache<String, SearchOutcome>,
    cache_hits: AtomicU64,
    cache_misses: AtomicU64,
    inflight: Arc<StdMutex<HashMap<String, broadcast::Sender<SearchOutcome>>>>,
    circuits: RwLock<HashMap<u32, CircuitState>>,
    limiters: RwLock<HashMap<u32, (u32, Arc<DirectLimiter>)>>,
    login_locks: RwLock<HashMap<u32, Arc<Mutex<()>>>>,
    client_pool: ClientPool,
    concurrency_limit: Arc<Semaphore>,
    search_deadline: Duration,
    logs: RwLock<VecDeque<LogEntry>>,
    started_at: chrono::DateTime<Utc>,
}

impl SearchEngine {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        store: Arc<StateStore>,
        history: Arc<ReleaseHistoryStore>,
        webhooks: Option<Arc<WebhookDispatcher>>,
        declarative_specs: HashMap<String, DeclarativeTrackerSpec>,
        cache_ttl_secs: u64,
        cache_max_bytes: u64,
        search_deadline_ms: u64,
        max_concurrency: usize,
    ) -> Self {
        let cache = Cache::builder()
            .weigher(|k: &String, v: &SearchOutcome| estimate_outcome_bytes(k, v))
            .max_capacity(cache_max_bytes.max(2 * 1024 * 1024))
            .time_to_live(Duration::from_secs(cache_ttl_secs.max(10)))
            .build();

        // Выделенный ограниченный воркер записи в SQLite WAL + Transactional Outbox Webhooks
        let (history_tx, mut history_rx) =
            mpsc::channel::<Vec<TrackerRelease>>(HISTORY_QUEUE_CAPACITY);
        let store_for_hist = Arc::clone(&store);
        std::thread::Builder::new()
            .name("tws-history-writer".to_string())
            .spawn(move || {
                while let Some(batch) = history_rx.blocking_recv() {
                    let hooks = store_for_hist.webhooks_blocking();
                    match history.ingest_releases_with_webhooks(&batch, &hooks) {
                        Ok(events) => {
                            if !events.is_empty()
                                && let Some(ref disp) = webhooks
                            {
                                disp.wake();
                            }
                        }
                        Err(err) => {
                            tracing::warn!(error = %err, "Failed to ingest releases into SQLite history");
                        }
                    }
                }
            })
            .ok();

        Self {
            store,
            history_tx,
            history_dropped_batches: AtomicU64::new(0),
            declarative_specs: StdRwLock::new(declarative_specs),
            cache,
            cache_hits: AtomicU64::new(0),
            cache_misses: AtomicU64::new(0),
            inflight: Arc::new(StdMutex::new(HashMap::new())),
            circuits: RwLock::new(HashMap::new()),
            limiters: RwLock::new(HashMap::new()),
            login_locks: RwLock::new(HashMap::new()),
            client_pool: ClientPool::new(),
            concurrency_limit: Arc::new(Semaphore::new(max_concurrency.clamp(1, 32))),
            search_deadline: Duration::from_millis(search_deadline_ms.clamp(2_000, 60_000)),
            logs: RwLock::new(VecDeque::with_capacity(LOG_RING_CAPACITY)),
            started_at: Utc::now(),
        }
    }

    pub fn capabilities_for(&self, slug: &str) -> TrackerCapabilities {
        let guard = self
            .declarative_specs
            .read()
            .unwrap_or_else(|e| e.into_inner());
        capabilities_for_slug(slug, &guard)
    }

    /// Горячая перезагрузка декларативных YAML-адаптеров без перезапуска сервера.
    pub fn reload_declarative_specs(
        &self,
        specs: HashMap<String, DeclarativeTrackerSpec>,
    ) -> usize {
        let count = specs.len();
        let mut guard = self
            .declarative_specs
            .write()
            .unwrap_or_else(|e| e.into_inner());
        *guard = specs;
        count
    }

    pub fn list_declarative_specs(&self) -> Vec<DeclarativeTrackerSpec> {
        let guard = self
            .declarative_specs
            .read()
            .unwrap_or_else(|e| e.into_inner());
        let mut list: Vec<_> = guard.values().cloned().collect();
        list.sort_by_key(|s| s.id);
        list
    }

    pub async fn diagnose_tracker(
        &self,
        tracker_id: u32,
    ) -> anyhow::Result<TrackerDiagnosticReport> {
        let tracker = self
            .store
            .get_tracker_by_id(tracker_id)
            .await
            .ok_or_else(|| anyhow::anyhow!("Tracker not found"))?;
        let client = self.client_pool.search_client(&tracker).await?;
        let auth = self.build_auth_context(&tracker);
        let report = run_tracker_diagnosis(&client, &tracker, &auth).await;
        if let Some(last) = report.mirrors.last()
            && let Some(secs) = last.retry_after_secs
        {
            let err = TransportError {
                state: last.search_access_state.unwrap_or(last.access_state),
                http_status: last.search_http_status.or(last.http_status),
                retry_after_secs: Some(secs),
                message: last
                    .search_error
                    .clone()
                    .or_else(|| last.error.clone())
                    .unwrap_or_else(|| last.recommendation.clone()),
            };
            self.record_failure(tracker_id, &err, Some(&last.mirror))
                .await;
        }
        Ok(report)
    }

    pub fn cache_stats(&self) -> (u64, u64) {
        (
            self.cache_hits.load(Ordering::Relaxed),
            self.cache_misses.load(Ordering::Relaxed),
        )
    }

    pub fn history_dropped_batches(&self) -> u64 {
        self.history_dropped_batches.load(Ordering::Relaxed)
    }

    pub fn enqueue_history_batch(&self, batch: Vec<TrackerRelease>) {
        if batch.is_empty() {
            return;
        }
        if self.history_tx.try_send(batch).is_err() {
            self.history_dropped_batches.fetch_add(1, Ordering::Relaxed);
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
        guard
            .iter()
            .rev()
            .take(limit.min(LOG_RING_CAPACITY))
            .cloned()
            .collect()
    }

    pub async fn clear_cache(&self) {
        self.cache.invalidate_all();
        self.cache.run_pending_tasks().await;
        self.push_log("info", "cache", "Search cache cleared manually")
            .await;
    }

    /// Тихая инвалидация поискового кэша (вызывается при изменении конфигурации трекеров / YAML-адаптеров).
    pub async fn invalidate_cache(&self) {
        self.cache.invalidate_all();
        self.cache.run_pending_tasks().await;
    }

    pub fn cache_entry_count(&self) -> u64 {
        self.cache.entry_count()
    }

    pub async fn evict_client(&self, tracker_id: u32) {
        self.client_pool.evict(tracker_id).await;
    }

    pub async fn health_for(&self, tracker: &TrackerConfig) -> TrackerHealthSnapshot {
        let base_session_status = compute_session_status(tracker, AccessState::Unknown);
        if !tracker.enabled {
            return TrackerHealthSnapshot {
                status: "disabled".to_string(),
                access_state: AccessState::Unknown,
                session_status: base_session_status,
                active_mirror: tracker.mirrors.first().cloned(),
                ..Default::default()
            };
        }
        let guard = self.circuits.read().await;
        if let Some(st) = guard.get(&tracker.id) {
            let mut snap = st.health.clone();
            snap.session_status = compute_session_status(tracker, snap.access_state);
            if let Some(until) = st.opened_until {
                let now = Instant::now();
                if now < until {
                    snap.status = "circuit_open".to_string();
                    snap.retry_after_secs = Some(until.duration_since(now).as_secs().max(1));
                } else {
                    snap.retry_after_secs = None;
                    if snap.status == "circuit_open" {
                        snap.status = "degraded".to_string();
                    }
                }
            } else {
                snap.retry_after_secs = None;
            }
            snap
        } else {
            TrackerHealthSnapshot {
                status: "unknown".to_string(),
                access_state: AccessState::Unknown,
                active_mirror: tracker.mirrors.first().cloned(),
                session_status: base_session_status,
                ..Default::default()
            }
        }
    }

    pub async fn reset_circuit(&self, tracker_id: u32) {
        let mut guard = self.circuits.write().await;
        if let Some(st) = guard.get_mut(&tracker_id) {
            st.opened_until = None;
            st.health.consecutive_failures = 0;
            st.health.retry_after_secs = None;
            st.health.status = "unknown".to_string();
            st.health.access_state = AccessState::Unknown;
            st.health.last_error = None;
        }
    }

    pub async fn search(self: &Arc<Self>, req: SearchRequest) -> SearchOutcome {
        let started = Instant::now();
        let cache_key = build_cache_key(&req);

        if !req.bypass_cache
            && let Some(mut cached) = self.cache.get(&cache_key).await
        {
            self.cache_hits.fetch_add(1, Ordering::Relaxed);
            cached.from_cache = true;
            cached.total_latency_ms = started.elapsed().as_millis() as u64;
            apply_limit(&mut cached, req.limit);
            return cached;
        }
        self.cache_misses.fetch_add(1, Ordering::Relaxed);

        // Cancellation-safe Singleflight:
        // Если уже идёт аналогичный запрос, подписываемся; если ведущий отменился — пробуем сами.
        loop {
            let maybe_rx = {
                let mut map = self.inflight.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(tx) = map.get(&cache_key) {
                    Some(tx.subscribe())
                } else {
                    let (tx, _rx) = broadcast::channel(1);
                    map.insert(cache_key.clone(), tx);
                    None
                }
            };

            if let Some(mut rx) = maybe_rx {
                match rx.recv().await {
                    Ok(mut shared) => {
                        shared.from_cache = true;
                        shared.total_latency_ms = started.elapsed().as_millis() as u64;
                        apply_limit(&mut shared, req.limit);
                        return shared;
                    }
                    Err(broadcast::error::RecvError::Closed) => {
                        // Ведущая задача была отменена (Drop-guard удалил ключ) — перезапускаем как ведущий
                        continue;
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        continue;
                    }
                }
            }

            let guard = InflightGuard {
                inflight: Arc::clone(&self.inflight),
                key: cache_key.clone(),
                completed: false,
            };

            let mut outcome = self.execute_parallel_search(&req, started).await;
            // Записываем полную пачку найденных раздач в SQLite WAL history через ограниченный фоновый воркер
            if !outcome.releases.is_empty() {
                self.enqueue_history_batch(outcome.releases.clone());
            }
            // Кэшируем полную (не обрезанную `limit` и дедлайном) выдачу
            if !outcome.releases.is_empty() && !outcome.partial && !req.bypass_cache {
                self.cache.insert(cache_key.clone(), outcome.clone()).await;
            }

            guard.complete(outcome.clone());
            apply_limit(&mut outcome, req.limit);
            return outcome;
        }
    }

    /// Лёгкая проверка трекера для автотеста:
    /// берёт максимум 1 раздачу (`limit = 1`) для подтверждения работоспособности парсера
    /// и НЕ записывает массовые результаты в SQLite history и поисковый кэш.
    pub async fn probe_tracker_search(
        self: &Arc<Self>,
        tracker_id: u32,
        query: &str,
        ignore_cooldown: bool,
    ) -> SearchOutcome {
        let started = Instant::now();
        let req = SearchRequest {
            query: query.to_string(),
            imdb_id: None,
            categories: Vec::new(),
            indexer_ids: Some(vec![tracker_id]),
            include_disabled: true,
            ignore_cooldown,
            limit: 1,
            bypass_cache: true,
        };
        let mut outcome = self.execute_parallel_search(&req, started).await;
        apply_limit(&mut outcome, 1);
        outcome
    }

    /// Потоковый поиск для SSE (`GET /api/tws/v1/search/stream`):
    /// отправляет результаты каждого трекера сразу по мере готовности, соблюдая общий deadline.
    pub fn search_stream(
        self: &Arc<Self>,
        req: SearchRequest,
    ) -> mpsc::Receiver<StreamSearchEvent> {
        let (tx, rx) = mpsc::channel(32);
        let engine = Arc::clone(self);
        tokio::spawn(async move {
            let started = Instant::now();
            let all_trackers = engine.store.trackers().await;
            let selected: Vec<TrackerConfig> = all_trackers
                .into_iter()
                .filter(|t| match req.indexer_ids {
                    Some(ref ids) => ids.contains(&t.id) && (req.include_disabled || t.enabled),
                    None => t.enabled,
                })
                .collect();

            let overall_deadline = selected
                .iter()
                .map(|t| engine.effective_tracker_deadline(t))
                .max()
                .unwrap_or(engine.search_deadline);
            let mut pending_meta: HashMap<u32, (String, String)> =
                HashMap::with_capacity(selected.len());
            let mut join_set = JoinSet::new();
            for tracker in selected {
                pending_meta.insert(tracker.id, (tracker.slug.clone(), tracker.name.clone()));
                let eng = Arc::clone(&engine);
                let req_clone = req.clone();
                join_set.spawn(async move {
                    let _permit = eng.concurrency_limit.acquire().await.ok();
                    eng.search_single_tracker(tracker, &req_clone, started)
                        .await
                });
            }

            let mut partial = false;
            let deadline_sleep =
                tokio::time::sleep(overall_deadline.saturating_sub(started.elapsed()));
            tokio::pin!(deadline_sleep);

            loop {
                tokio::select! {
                    biased;
                    maybe_res = join_set.join_next() => {
                        match maybe_res {
                            Some(Ok((items, diag))) => {
                                partial |= !diag.ok;
                                pending_meta.remove(&diag.indexer_id);
                                if !items.is_empty() {
                                    engine.enqueue_history_batch(items.clone());
                                }
                                if tx.send(StreamSearchEvent::Tracker { diagnostic: diag, releases: items }).await.is_err() {
                                    join_set.abort_all();
                                    return;
                                }
                            }
                            Some(Err(_)) => {partial = true;}
                            None => break,
                        }
                    }
                    _ = &mut deadline_sleep => {
                        partial |= !pending_meta.is_empty();
                        join_set.abort_all();
                        let elapsed = started.elapsed().as_millis() as u64;
                        let deadline_ms = overall_deadline.as_millis() as u64;
                        for (id, (slug, name)) in pending_meta.drain() {
                            let diag = TrackerSearchDiagnostic {
                                skipped: false,
                                indexer_id: id,
                                slug,
                                name,
                                ok: false,
                                access_state: AccessState::NetworkError,
                                http_status: None,
                                latency_ms: elapsed,
                                count: 0,
                                error: Some(format!("Search deadline exceeded ({deadline_ms}ms)")),
                                mirror: None,
                                via_gateway: false,
                                gateway: Default::default(),
                                failure_stage: Some("deadline"),
                            };
                            let _ = tx.send(StreamSearchEvent::Tracker { diagnostic: diag, releases: Vec::new() }).await;
                        }
                        break;
                    }
                }
            }

            let _ = tx
                .send(StreamSearchEvent::Done {
                    partial,
                    total_latency_ms: started.elapsed().as_millis() as u64,
                })
                .await;
        });
        rx
    }

    /// Эффективный дедлайн одного трекера: для настроенного шлюза браузерное
    /// решение challenge занимает десятки секунд, поэтому бюджет не меньше
    /// `timeout_secs` трекера; для остальных — общий дедлайн поиска.
    fn effective_tracker_deadline(&self, tracker: &TrackerConfig) -> Duration {
        if tracker
            .external_gateway_url
            .as_deref()
            .is_some_and(|v| !v.trim().is_empty())
        {
            self.search_deadline
                .max(Duration::from_secs(tracker.timeout_secs))
                .max(Duration::from_secs(120))
        } else {
            self.search_deadline
        }
    }

    async fn execute_parallel_search(
        self: &Arc<Self>,
        req: &SearchRequest,
        started: Instant,
    ) -> SearchOutcome {
        let all_trackers = self.store.trackers().await;
        let selected: Vec<TrackerConfig> = all_trackers
            .into_iter()
            .filter(|t| match req.indexer_ids {
                Some(ref ids) => ids.contains(&t.id) && (req.include_disabled || t.enabled),
                None => t.enabled,
            })
            .collect();

        if selected.is_empty() {
            return SearchOutcome {
                releases: Vec::new(),
                diagnostics: Vec::new(),
                from_cache: false,
                partial: false,
                total_latency_ms: started.elapsed().as_millis() as u64,
            };
        }

        let overall_deadline = selected
            .iter()
            .map(|t| self.effective_tracker_deadline(t))
            .max()
            .unwrap_or(self.search_deadline);
        let mut pending_meta: HashMap<u32, (String, String)> =
            HashMap::with_capacity(selected.len());
        let mut join_set = JoinSet::new();
        for tracker in selected {
            pending_meta.insert(tracker.id, (tracker.slug.clone(), tracker.name.clone()));
            let engine = Arc::clone(self);
            let req_clone = req.clone();
            join_set.spawn(async move {
                let _permit = engine.concurrency_limit.acquire().await.ok();
                engine
                    .search_single_tracker(tracker, &req_clone, started)
                    .await
            });
        }

        let mut releases = Vec::new();
        let mut diagnostics = Vec::new();
        let mut partial = false;

        let deadline_sleep = tokio::time::sleep(overall_deadline.saturating_sub(started.elapsed()));
        tokio::pin!(deadline_sleep);

        loop {
            tokio::select! {
                biased;
                maybe_res = join_set.join_next() => {
                    match maybe_res {
                        Some(Ok((mut items, diag))) => {
                            partial |= !diag.ok;
                            pending_meta.remove(&diag.indexer_id);
                            releases.append(&mut items);
                            diagnostics.push(diag);
                        }
                        Some(Err(_)) => {partial = true;}
                        None => break,
                    }
                }
                _ = &mut deadline_sleep => {
                    partial |= !pending_meta.is_empty();
                    join_set.abort_all();
                    let elapsed = started.elapsed().as_millis() as u64;
                    let deadline_ms = overall_deadline.as_millis() as u64;
                    for (id, (slug, name)) in pending_meta.drain() {
                        let msg = format!("Search deadline exceeded ({deadline_ms}ms)");
                        self.record_failure(
                            id,
                            &TransportError::new(AccessState::NetworkError, msg.clone()),
                            None,
                        )
                        .await;
                        diagnostics.push(TrackerSearchDiagnostic {
                            skipped: false,
                            indexer_id: id,
                            slug,
                            name,
                            ok: false,
                            access_state: AccessState::NetworkError,
                            http_status: None,
                            latency_ms: elapsed,
                            count: 0,
                            error: Some(msg),
                            mirror: None,
                            via_gateway: false,
                            gateway: Default::default(),
                            failure_stage: Some("deadline"),
                        });
                    }
                    break;
                }
            }
        }

        diagnostics.sort_by_key(|d| d.indexer_id);

        if !req.categories.is_empty() {
            releases.retain(|rel| {
                rel.categories.is_empty()
                    || rel.categories.iter().any(|c| {
                        req.categories.contains(c)
                            || req.categories.iter().any(|req_cat| {
                                (*req_cat % 1000 == 0) && (*c / 1000 == *req_cat / 1000)
                            })
                    })
            });
        }

        sort_releases(&mut releases);

        SearchOutcome {
            releases,
            diagnostics,
            from_cache: false,
            partial,
            total_latency_ms: started.elapsed().as_millis() as u64,
        }
    }

    async fn search_single_tracker(
        &self,
        tracker: TrackerConfig,
        req: &SearchRequest,
        search_started: Instant,
    ) -> (Vec<TrackerRelease>, TrackerSearchDiagnostic) {
        let started = Instant::now();

        // Трекеры без поддержки IMDb не должны получать `imdbId`-only запросы:
        // иначе они ищут пустую строку, выжигают rate limit и возвращают случайные раздачи с главной.
        let is_imdb_only = req.query.trim().is_empty()
            && req.imdb_id.as_deref().is_some_and(|s| !s.trim().is_empty());
        if is_imdb_only && !self.capabilities_for(&tracker.slug).supports_imdb {
            return (
                Vec::new(),
                TrackerSearchDiagnostic {
                    skipped: true,
                    indexer_id: tracker.id,
                    slug: tracker.slug,
                    name: tracker.name,
                    ok: true,
                    access_state: AccessState::Available,
                    http_status: None,
                    latency_ms: 0,
                    count: 0,
                    error: Some("IMDb-only search is not supported by this tracker".to_string()),
                    mirror: None,
                    via_gateway: false,
                    gateway: Default::default(),
                    failure_stage: Some("unsupported_imdb"),
                },
            );
        }

        // Cooldown check (Circuit Breaker, 429 Retry-After или ручная пауза после капчи/авторизации).
        // `bypass_cache` НЕ обходит cooldown — его может игнорировать только явный админский `ignore_cooldown`.
        if !req.ignore_cooldown
            && let Some((state, remaining_secs)) = self.active_cooldown(tracker.id).await
        {
            let err_msg = match state {
                AccessState::RateLimited => {
                    format!("Rate limited (cooldown {remaining_secs}s)")
                }
                AccessState::CaptchaRequired => {
                    format!(
                        "CAPTCHA required — paused for {remaining_secs}s (reset after updating cookie/proxy)"
                    )
                }
                AccessState::ChallengeRequired => {
                    format!("Anti-bot challenge detected — paused for {remaining_secs}s")
                }
                AccessState::AuthenticationRequired | AccessState::SessionExpired => {
                    format!("Authentication needed — paused for {remaining_secs}s")
                }
                _ => format!("Circuit breaker open (cooldown {remaining_secs}s)"),
            };
            return (
                Vec::new(),
                TrackerSearchDiagnostic {
                    skipped: true,
                    indexer_id: tracker.id,
                    slug: tracker.slug,
                    name: tracker.name,
                    ok: false,
                    access_state: state,
                    http_status: None,
                    latency_ms: 0,
                    count: 0,
                    error: Some(err_msg),
                    mirror: None,
                    via_gateway: false,
                    gateway: Default::default(),
                    failure_stage: Some("cooldown"),
                },
            );
        }

        let adapter = {
            let guard = self
                .declarative_specs
                .read()
                .unwrap_or_else(|e| e.into_inner());
            adapter_for_slug(&tracker.slug, &guard)
        };
        let Some(adapter) = adapter else {
            return (
                Vec::new(),
                TrackerSearchDiagnostic {
                    skipped: false,
                    indexer_id: tracker.id,
                    slug: tracker.slug,
                    name: tracker.name,
                    ok: false,
                    access_state: AccessState::Unknown,
                    http_status: None,
                    latency_ms: 0,
                    count: 0,
                    error: Some("No adapter registered".to_string()),
                    mirror: None,
                    via_gateway: false,
                    gateway: Default::default(),
                    failure_stage: Some("adapter"),
                },
            );
        };

        let client = match self.client_pool.search_client(&tracker).await {
            Ok(c) => c,
            Err(err) => {
                let te = TransportError::new(
                    AccessState::NetworkError,
                    format!("HTTP client error: {err}"),
                );
                self.record_failure(tracker.id, &te, None).await;
                return (
                    Vec::new(),
                    TrackerSearchDiagnostic {
                        skipped: false,
                        indexer_id: tracker.id,
                        slug: tracker.slug,
                        name: tracker.name,
                        ok: false,
                        access_state: te.state,
                        http_status: te.http_status,
                        latency_ms: started.elapsed().as_millis() as u64,
                        count: 0,
                        error: Some(te.message),
                        mirror: None,
                        via_gateway: false,
                        gateway: Default::default(),
                        failure_stage: Some("client"),
                    },
                );
            }
        };

        let mut auth = self.build_auth_context(&tracker);
        // Трекер с настроенным шлюзом: браузерное решение challenge занимает
        // десятки секунд и не укладывается в общий дедлайн поиска (15с).
        // Для таких трекеров бюджет поиска — как минимум timeout трекера.
        auth.deadline = Some(search_started + self.effective_tracker_deadline(&tracker));
        let mut best_err = TransportError::new(AccessState::NetworkError, "No mirrors configured");
        let mut failure_stage = "search";
        let mut best_mirror: Option<String> = tracker.mirrors.first().cloned();
        let mut relogin_attempted = false;

        for mirror in tracker.permitted_mirrors() {
            if auth.deadline.is_some_and(|end| {
                end.saturating_duration_since(Instant::now()) <= Duration::from_millis(50)
            }) {
                if best_err.message == "No mirrors configured" {
                    best_err =
                        TransportError::new(AccessState::NetworkError, "Истёк общий срок поиска");
                    failure_stage = "deadline";
                }
                break;
            }
            // Если трекер требует авторизацию и куки ещё нет — логинимся один раз и сохраняем сессию
            if tracker.requires_auth
                && auth.cookie.is_none()
                && (auth.username.is_none() || auth.password.is_none())
            {
                failure_stage = "login";
                best_err =
                    TransportError::new(AccessState::AuthenticationRequired, "Требуется вход");
                break;
            }
            if tracker.requires_auth
                && auth.cookie.is_none()
                && auth.username.is_some()
                && auth.password.is_some()
            {
                relogin_attempted = true;
                match self
                    .login_once(adapter.as_ref(), &client, mirror, &tracker, &mut auth)
                    .await
                {
                    Ok(Some(cookie)) => {
                        auth.cookie = Some(cookie.clone());
                        let _ = self
                            .store
                            .save_session(&tracker, &cookie, auth.user_agent.as_deref(), false)
                            .await;
                    }
                    Ok(None) => {}
                    Err(err) => {
                        let te = TransportError::from_anyhow(&err);
                        if te.state.diagnostic_priority() >= best_err.state.diagnostic_priority() {
                            failure_stage = "login";
                            best_err = te;
                            best_mirror = Some(mirror.clone());
                        }
                        break;
                    }
                }
            }

            let mut stage = "search";
            let mut attempt_res = self
                .search_once(adapter.as_ref(), &client, mirror, &tracker, &auth, req)
                .await;

            // Автоматический 1× re-login при протухшей сессии (SessionExpired)
            if let Err(ref err) = attempt_res {
                let te = TransportError::from_anyhow(err);
                if te.state == AccessState::SessionExpired
                    && tracker.cookie_enc.is_none()
                    && !relogin_attempted
                    && auth.username.is_some()
                    && auth.password.is_some()
                {
                    relogin_attempted = true;

                    match self
                        .login_once(adapter.as_ref(), &client, mirror, &tracker, &mut auth)
                        .await
                    {
                        Ok(Some(new_cookie)) => {
                            auth.cookie = Some(new_cookie.clone());
                            let _ = self
                                .store
                                .save_session(
                                    &tracker,
                                    &new_cookie,
                                    auth.user_agent.as_deref(),
                                    false,
                                )
                                .await;
                            self.push_log(
                                "info",
                                &tracker.slug,
                                format!("Session expired — auto-relogin OK via {mirror}"),
                            )
                            .await;
                            attempt_res = self
                                .search_once(
                                    adapter.as_ref(),
                                    &client,
                                    mirror,
                                    &tracker,
                                    &auth,
                                    req,
                                )
                                .await;
                        }
                        Ok(None) => {}
                        Err(login_err) => {
                            stage = "login";
                            attempt_res = Err(login_err);
                        }
                    }
                }
            }

            match attempt_res {
                Ok(items) => {
                    let latency = started.elapsed().as_millis() as u64;
                    let used_gw = auth.used_gateway();
                    if let Some(fresh_cookie) = auth.take_refreshed_cookie() {
                        let merged_cookie =
                            merge_cookie_headers(auth.cookie.as_deref(), &fresh_cookie);
                        let fresh_ua = auth
                            .take_refreshed_user_agent()
                            .or_else(|| auth.user_agent.clone());
                        let _ = self
                            .store
                            .save_session(&tracker, &merged_cookie, fresh_ua.as_deref(), false)
                            .await;
                        self.push_log(
                            "info",
                            &tracker.slug,
                            format!(
                                "Session cookie + UA refreshed via External Gateway ({mirror})"
                            ),
                        )
                        .await;
                    }
                    self.record_success(tracker.id, latency, mirror).await;
                    return (
                        items.clone(),
                        TrackerSearchDiagnostic {
                            skipped: false,
                            indexer_id: tracker.id,
                            slug: tracker.slug.clone(),
                            name: tracker.name.clone(),
                            ok: true,
                            access_state: AccessState::Available,
                            http_status: Some(200),
                            latency_ms: latency,
                            count: items.len(),
                            error: None,
                            mirror: Some(mirror.clone()),
                            via_gateway: used_gw,
                            gateway: auth.gateway_stats(),
                            failure_stage: None,
                        },
                    );
                }
                Err(err) => {
                    let te = TransportError::from_anyhow(&err);
                    // Сохраняем наиболее диагностически значимую ошибку при переборе зеркал
                    if te.retry_after_secs.is_some()
                        || best_err.message == "No mirrors configured"
                        || te.state.diagnostic_priority() > best_err.state.diagnostic_priority()
                    {
                        failure_stage = stage;
                        best_err = te.clone();
                        best_mirror = Some(mirror.clone());
                    }
                    // Если сервер явно ответил 429 — нет смысла долбить остальные зеркала того же трекера
                    if te.retry_after_secs.is_some()
                        || te.state.needs_manual_attention()
                        || te.state == AccessState::AccessDenied
                    {
                        break;
                    }
                }
            }
        }

        let latency = started.elapsed().as_millis() as u64;
        self.record_failure(tracker.id, &best_err, best_mirror.as_deref())
            .await;
        self.push_log(
            "warn",
            &tracker.slug,
            format!(
                "Search failed [{failure_stage}] ({}ms): {}",
                latency, best_err.message
            ),
        )
        .await;

        (
            Vec::new(),
            TrackerSearchDiagnostic {
                skipped: false,
                indexer_id: tracker.id,
                slug: tracker.slug,
                name: tracker.name,
                ok: false,
                access_state: best_err.state,
                http_status: best_err.http_status,
                latency_ms: latency,
                count: 0,
                error: Some(best_err.message),
                mirror: best_mirror,
                via_gateway: auth.used_gateway(),
                gateway: auth.gateway_stats(),
                failure_stage: Some(failure_stage),
            },
        )
    }

    /// Инкрементальный сбор ленты свежих раздач одного трекера через `adapter.fetch_latest_page()`
    /// с пагинацией catch-up до `prev_top_guid` и обнаружением разрывов (`gap_detected`).
    pub async fn poll_tracker_latest_catchup(
        &self,
        tracker: TrackerConfig,
        prev_top_guid: Option<&str>,
        max_pages: usize,
        per_page_limit: usize,
    ) -> FeedCatchupResult {
        let started = Instant::now();
        let max_pages = max_pages.clamp(1, 12);
        let prev_norm = prev_top_guid.map(normalize_listing_guid);

        if let Some((state, remaining_secs)) = self.active_cooldown(tracker.id).await {
            return FeedCatchupResult {
                releases: Vec::new(),
                diagnostic: TrackerSearchDiagnostic {
                    skipped: true,
                    indexer_id: tracker.id,
                    slug: tracker.slug,
                    name: tracker.name,
                    ok: false,
                    access_state: state,
                    http_status: None,
                    latency_ms: 0,
                    count: 0,
                    error: Some(format!("Tracker in cooldown ({remaining_secs}s)")),
                    mirror: None,
                    via_gateway: false,
                    gateway: Default::default(),
                    failure_stage: Some("cooldown"),
                },
                pages_scanned: 0,
                gap_detected: false,
            };
        }

        let adapter = {
            let guard = self
                .declarative_specs
                .read()
                .unwrap_or_else(|e| e.into_inner());
            adapter_for_slug(&tracker.slug, &guard)
        };
        let Some(adapter) = adapter else {
            return FeedCatchupResult {
                releases: Vec::new(),
                diagnostic: TrackerSearchDiagnostic {
                    skipped: false,
                    indexer_id: tracker.id,
                    slug: tracker.slug,
                    name: tracker.name,
                    ok: false,
                    access_state: AccessState::Unknown,
                    http_status: None,
                    latency_ms: 0,
                    count: 0,
                    error: Some("No adapter registered".to_string()),
                    mirror: None,
                    via_gateway: false,
                    gateway: Default::default(),
                    failure_stage: Some("adapter"),
                },
                pages_scanned: 0,
                gap_detected: false,
            };
        };

        let client = match self.client_pool.search_client(&tracker).await {
            Ok(c) => c,
            Err(err) => {
                let te = TransportError::new(
                    AccessState::NetworkError,
                    format!("HTTP client error: {err}"),
                );
                self.record_failure(tracker.id, &te, None).await;
                return FeedCatchupResult {
                    releases: Vec::new(),
                    diagnostic: TrackerSearchDiagnostic {
                        skipped: false,
                        indexer_id: tracker.id,
                        slug: tracker.slug,
                        name: tracker.name,
                        ok: false,
                        access_state: te.state,
                        http_status: te.http_status,
                        latency_ms: started.elapsed().as_millis() as u64,
                        count: 0,
                        error: Some(te.message),
                        mirror: None,
                        via_gateway: false,
                        gateway: Default::default(),
                        failure_stage: Some("client"),
                    },
                    pages_scanned: 0,
                    gap_detected: false,
                };
            }
        };

        let mut auth = self.build_auth_context(&tracker);
        let mut best_err = TransportError::new(AccessState::NetworkError, "No mirrors configured");
        let mut failure_stage = "feed";
        let mut best_mirror: Option<String> = tracker.mirrors.first().cloned();
        let mut relogin_attempted = false;

        for mirror in tracker.permitted_mirrors() {
            if tracker.requires_auth
                && auth.cookie.is_none()
                && (auth.username.is_none() || auth.password.is_none())
            {
                failure_stage = "login";
                best_err =
                    TransportError::new(AccessState::AuthenticationRequired, "Требуется вход");
                break;
            }
            if tracker.requires_auth
                && auth.cookie.is_none()
                && auth.username.is_some()
                && auth.password.is_some()
            {
                relogin_attempted = true;
                match self
                    .login_once(adapter.as_ref(), &client, mirror, &tracker, &mut auth)
                    .await
                {
                    Ok(Some(cookie)) => {
                        auth.cookie = Some(cookie.clone());
                        let _ = self
                            .store
                            .save_session(&tracker, &cookie, auth.user_agent.as_deref(), false)
                            .await;
                    }
                    Ok(None) => {}
                    Err(err) => {
                        failure_stage = "login";
                        best_err = TransportError::from_anyhow(&err);
                        best_mirror = Some(mirror.clone());
                        break;
                    }
                }
            }

            self.acquire_rate_limit(tracker.id, tracker.rate_limit_per_min)
                .await;
            let mut stage = "feed";
            let mut page0_res = adapter
                .fetch_latest_page(&client, mirror, &tracker, &auth, 0, per_page_limit)
                .await;

            if let Err(ref err) = page0_res {
                let te = TransportError::from_anyhow(err);
                if te.state == AccessState::SessionExpired
                    && tracker.cookie_enc.is_none()
                    && !relogin_attempted
                    && auth.username.is_some()
                    && auth.password.is_some()
                {
                    relogin_attempted = true;

                    match self
                        .login_once(adapter.as_ref(), &client, mirror, &tracker, &mut auth)
                        .await
                    {
                        Ok(Some(new_cookie)) => {
                            auth.cookie = Some(new_cookie.clone());
                            let _ = self
                                .store
                                .save_session(
                                    &tracker,
                                    &new_cookie,
                                    auth.user_agent.as_deref(),
                                    false,
                                )
                                .await;
                            self.acquire_rate_limit(tracker.id, tracker.rate_limit_per_min)
                                .await;
                            page0_res = adapter
                                .fetch_latest_page(
                                    &client,
                                    mirror,
                                    &tracker,
                                    &auth,
                                    0,
                                    per_page_limit,
                                )
                                .await;
                        }
                        Ok(None) => {}
                        Err(err) => {
                            stage = "login";
                            page0_res = Err(err);
                        }
                    }
                }
            }

            match page0_res {
                Ok(page0_items) => {
                    let mut collected: Vec<TrackerRelease> = Vec::new();
                    let mut seen_guids: std::collections::HashSet<String> =
                        std::collections::HashSet::new();
                    let mut pages_scanned: u32 = 1;
                    let mut page_error = None;

                    let (mut reached_prev, _) = append_feed_page(
                        page0_items,
                        prev_norm.as_deref(),
                        &mut seen_guids,
                        &mut collected,
                    );

                    // Catch-up по следующим страницам, если предыдущий checkpoint ещё не достигнут
                    if !reached_prev && prev_norm.is_some() && !collected.is_empty() {
                        for page in 1..max_pages {
                            self.acquire_rate_limit(tracker.id, tracker.rate_limit_per_min)
                                .await;
                            match adapter
                                .fetch_latest_page(
                                    &client,
                                    mirror,
                                    &tracker,
                                    &auth,
                                    page,
                                    per_page_limit,
                                )
                                .await
                            {
                                Ok(next_items) if next_items.is_empty() => break,
                                Ok(next_items) => {
                                    pages_scanned += 1;
                                    let (hit_prev, added) = append_feed_page(
                                        next_items,
                                        prev_norm.as_deref(),
                                        &mut seen_guids,
                                        &mut collected,
                                    );
                                    if hit_prev {
                                        reached_prev = true;
                                        break;
                                    }
                                    if added == 0 {
                                        break;
                                    }
                                }
                                Err(err) => {
                                    page_error = Some(TransportError::from_anyhow(&err));
                                    break;
                                }
                            }
                        }
                    }

                    let gap_detected = prev_norm.is_some() && !reached_prev;
                    let latency = started.elapsed().as_millis() as u64;
                    let used_gw = auth.used_gateway();
                    if let Some(fresh_cookie) = auth.take_refreshed_cookie() {
                        let merged_cookie =
                            merge_cookie_headers(auth.cookie.as_deref(), &fresh_cookie);
                        let fresh_ua = auth
                            .take_refreshed_user_agent()
                            .or_else(|| auth.user_agent.clone());
                        let _ = self
                            .store
                            .save_session(&tracker, &merged_cookie, fresh_ua.as_deref(), false)
                            .await;
                    }
                    if let Some(err) = &page_error {
                        self.record_failure(tracker.id, err, Some(mirror)).await;
                    } else if !gap_detected {
                        self.record_success(tracker.id, latency, mirror).await;
                    }
                    let count = collected.len();
                    return FeedCatchupResult {
                        releases: collected,
                        diagnostic: TrackerSearchDiagnostic {
                            skipped: false,
                            indexer_id: tracker.id,
                            slug: tracker.slug.clone(),
                            name: tracker.name.clone(),
                            ok: !gap_detected,
                            access_state: page_error.as_ref().map(|e| e.state).unwrap_or(
                                if gap_detected {
                                    AccessState::ParseError
                                } else {
                                    AccessState::Available
                                },
                            ),
                            http_status: page_error.as_ref().map_or(Some(200), |e| e.http_status),
                            latency_ms: latency,
                            count,
                            error: page_error.map(|e| e.message),
                            mirror: Some(mirror.clone()),
                            via_gateway: used_gw,
                            gateway: auth.gateway_stats(),
                            failure_stage: gap_detected.then_some("feed"),
                        },
                        pages_scanned,
                        gap_detected,
                    };
                }
                Err(err) => {
                    let te = TransportError::from_anyhow(&err);
                    if te.retry_after_secs.is_some()
                        || best_err.message == "No mirrors configured"
                        || te.state.diagnostic_priority() > best_err.state.diagnostic_priority()
                    {
                        failure_stage = stage;
                        best_err = te.clone();
                        best_mirror = Some(mirror.clone());
                    }
                    if te.retry_after_secs.is_some()
                        || te.state.needs_manual_attention()
                        || te.state == AccessState::AccessDenied
                    {
                        break;
                    }
                }
            }
        }

        let latency = started.elapsed().as_millis() as u64;
        self.record_failure(tracker.id, &best_err, best_mirror.as_deref())
            .await;
        FeedCatchupResult {
            releases: Vec::new(),
            diagnostic: TrackerSearchDiagnostic {
                skipped: false,
                indexer_id: tracker.id,
                slug: tracker.slug,
                name: tracker.name,
                ok: false,
                access_state: best_err.state,
                http_status: best_err.http_status,
                latency_ms: latency,
                count: 0,
                error: Some(best_err.message),
                mirror: best_mirror,
                via_gateway: auth.used_gateway(),
                gateway: auth.gateway_stats(),
                failure_stage: Some(failure_stage),
            },
            pages_scanned: 0,
            gap_detected: false,
        }
    }

    pub async fn relogin_tracker(&self, tracker_id: u32) -> anyhow::Result<String> {
        let tracker = self
            .store
            .get_tracker_by_id(tracker_id)
            .await
            .ok_or_else(|| anyhow::anyhow!("Tracker not found"))?;
        let adapter = {
            let guard = self
                .declarative_specs
                .read()
                .unwrap_or_else(|e| e.into_inner());
            adapter_for_slug(&tracker.slug, &guard)
        }
        .ok_or_else(|| anyhow::anyhow!("Adapter not found"))?;
        let client = self.client_pool.search_client(&tracker).await?;
        let mut auth = self.build_auth_context(&tracker);

        let mut last_err = anyhow::anyhow!("No mirrors configured");
        for mirror in tracker.permitted_mirrors() {
            match self
                .login_once_inner(
                    adapter.as_ref(),
                    &client,
                    mirror,
                    &tracker,
                    &mut auth,
                    false,
                )
                .await
            {
                Ok(Some(cookie)) => {
                    self.store
                        .save_session(&tracker, &cookie, auth.user_agent.as_deref(), true)
                        .await?;
                    self.reset_circuit(tracker.id).await;
                    self.push_log("info", &tracker.slug, format!("Relogin OK via {mirror}"))
                        .await;
                    return Ok(mirror.clone());
                }
                Ok(None) => {
                    self.reset_circuit(tracker.id).await;
                    return Ok(mirror.clone());
                }
                Err(err) => {
                    let te = TransportError::from_anyhow(&err);
                    self.record_failure(tracker.id, &te, Some(mirror)).await;
                    last_err = err;
                }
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
        anyhow::ensure!(tracker.enabled, "Трекер отключён");
        ensure_allowed_download_host(target, tracker.permitted_mirrors())?;
        if tracker.has_credentials() && !target.starts_with("magnet:") {
            let base = url::Url::parse(
                tracker
                    .mirrors
                    .first()
                    .ok_or_else(|| anyhow::anyhow!("Нет зеркала"))?,
            )?;
            anyhow::ensure!(
                base.origin() == url::Url::parse(target)?.origin(),
                "Недопустимый источник загрузки"
            );
        }

        let adapter = {
            let guard = self
                .declarative_specs
                .read()
                .unwrap_or_else(|e| e.into_inner());
            adapter_for_slug(&tracker.slug, &guard)
        }
        .ok_or_else(|| anyhow::anyhow!("Adapter not found"))?;
        let client = self.client_pool.download_client(&tracker).await?;
        let auth = self.build_auth_context(&tracker);
        let base = tracker
            .mirrors
            .first()
            .map(String::as_str)
            .unwrap_or("https://localhost");

        adapter.download(&client, base, &auth, target).await
    }

    /// Ожидание лимита и поиск делят один срок с предыдущими этапами.
    /// Если локальный rate limiter не освобождается за 4с (или остаток срока),
    /// завершаем попытку быстро с `RateLimited` без 15-секундного зависания всего батча.
    async fn search_once(
        &self,
        adapter: &dyn TrackerAdapter,
        client: &reqwest::Client,
        mirror: &str,
        tracker: &TrackerConfig,
        auth: &TrackerAuthContext,
        req: &SearchRequest,
    ) -> anyhow::Result<Vec<TrackerRelease>> {
        let rl_budget = match auth.deadline {
            Some(deadline) => deadline
                .saturating_duration_since(Instant::now())
                .saturating_sub(Duration::from_millis(250))
                .min(Duration::from_secs(4)),
            None => Duration::from_secs(4),
        };
        if rl_budget.is_zero()
            || tokio::time::timeout(
                rl_budget,
                self.acquire_rate_limit(tracker.id, tracker.rate_limit_per_min),
            )
            .await
            .is_err()
        {
            return Err(TransportError::new(
                AccessState::RateLimited,
                format!(
                    "{} локальный лимит ({} req/min) временно перегружен",
                    tracker.name, tracker.rate_limit_per_min
                ),
            )
            .with_retry_after(5)
            .into());
        }

        let attempt = adapter.search(client, mirror, tracker, auth, req);
        let Some(deadline) = auth.deadline else {
            return attempt.await;
        };
        let remaining = deadline
            .saturating_duration_since(Instant::now())
            .saturating_sub(Duration::from_millis(50));
        let expired = || TransportError::new(AccessState::NetworkError, "Истёк общий срок поиска");
        if remaining.is_zero() {
            return Err(expired().into());
        }
        tokio::time::timeout(remaining, attempt)
            .await
            .map_err(|_| expired())?
    }

    async fn login_lock(&self, tracker_id: u32) -> Arc<Mutex<()>> {
        {
            let guard = self.login_locks.read().await;
            if let Some(lock) = guard.get(&tracker_id) {
                return Arc::clone(lock);
            }
        }
        let mut guard = self.login_locks.write().await;
        Arc::clone(
            guard
                .entry(tracker_id)
                .or_insert_with(|| Arc::new(Mutex::new(()))),
        )
    }

    /// Одна попытка входа. Ограничение частоты и запрос входят в бюджет поиска.
    /// Если прямой логин упёрся в anti-bot challenge и у трекера настроен
    /// доверенный External Gateway, один раз получаем `cf_clearance` (и UA
    /// браузера шлюза) GET-запросом через шлюз, подмешиваем их в auth-контекст
    /// и повторяем логин. Seed-повтор сознательно вне поискового дедлайна:
    /// это разовая операция на логин, её бюджет — timeout трекера. Сам POST
    /// логина идёт напрямую (браузерные гейтвеи уровня Byparr не умеют POST).
    async fn login_once(
        &self,
        adapter: &dyn TrackerAdapter,
        client: &reqwest::Client,
        mirror: &str,
        tracker: &TrackerConfig,
        auth: &mut TrackerAuthContext,
    ) -> anyhow::Result<Option<String>> {
        self.login_once_inner(adapter, client, mirror, tracker, auth, true)
            .await
    }

    async fn login_once_inner(
        &self,
        adapter: &dyn TrackerAdapter,
        client: &reqwest::Client,
        mirror: &str,
        tracker: &TrackerConfig,
        auth: &mut TrackerAuthContext,
        allow_reuse_fresh_session: bool,
    ) -> anyhow::Result<Option<String>> {
        let prev_cookie = auth.cookie.clone();
        // Сериализуем вход и seed-clearance по трекеру: при параллельном поиске
        // в Byparr уходит только один браузерный запрос, а остальные потоки
        // подхватывают уже сохранённую свежую сессию.
        let lock = self.login_lock(tracker.id).await;
        let _guard = lock.lock().await;

        if allow_reuse_fresh_session
            && let Some(latest) = self.store.get_tracker_by_id(tracker.id).await
            && let Some(stored_session) = self.store.decrypt_opt(&latest.session_cookie_enc)
            && !stored_session.trim().is_empty()
            && prev_cookie.as_deref() != Some(stored_session.as_str())
        {
            auth.cookie = Some(stored_session.clone());
            if latest.session_user_agent.is_some() {
                auth.user_agent = latest.session_user_agent;
            }
            return Ok(Some(stored_session));
        }

        let mut seeded = false;
        let mut cookie = match self
            .login_attempt(adapter, client, mirror, tracker, auth, true)
            .await
        {
            Ok(cookie) => cookie,
            Err(err) => {
                let state = TransportError::from_anyhow(&err).state;
                if !matches!(
                    state,
                    AccessState::ChallengeRequired
                        | AccessState::CaptchaRequired
                        | AccessState::AccessDenied
                ) || !self.seed_gateway_clearance(tracker, mirror, auth).await
                {
                    return Err(err);
                }
                seeded = true;
                self.login_attempt(adapter, client, mirror, tracker, auth, false)
                    .await?
            }
        };
        // Сохранить seeded clearance в возвращаемой сессии: иначе вызывающий
        // код перезапишет auth.cookie только сессионной cookie логина, и
        // следующий прямой запрос снова упрётся в CF.
        if seeded
            && let Some(pair) = clearance_cookie_pair(auth.cookie.as_deref())
            && cookie
                .as_deref()
                .is_none_or(|c| !c.contains("cf_clearance="))
        {
            cookie = Some(merge_cookie_headers(cookie.as_deref(), &pair));
        }
        if tracker.requires_auth && cookie.as_deref().is_none_or(|v| v.trim().is_empty()) {
            return Err(TransportError::new(
                AccessState::AuthenticationRequired,
                "Сессия не подтверждена",
            )
            .into());
        }
        if allow_reuse_fresh_session && let Some(ref fresh) = cookie {
            let _ = self
                .store
                .save_session(tracker, fresh, auth.user_agent.as_deref(), false)
                .await;
        }
        Ok(cookie)
    }

    async fn login_attempt(
        &self,
        adapter: &dyn TrackerAdapter,
        client: &reqwest::Client,
        mirror: &str,
        tracker: &TrackerConfig,
        auth: &TrackerAuthContext,
        bounded: bool,
    ) -> anyhow::Result<Option<String>> {
        let timeout =
            || TransportError::new(AccessState::NetworkError, "Истёк срок входа на трекер");
        let attempt = async {
            self.acquire_rate_limit(tracker.id, tracker.rate_limit_per_min)
                .await;
            adapter.login(client, mirror, auth).await
        };
        if bounded && let Some(deadline) = auth.deadline {
            let budget = deadline
                .saturating_duration_since(Instant::now())
                .saturating_sub(Duration::from_millis(100));
            if budget.is_zero() {
                return Err(timeout().into());
            }
            tokio::time::timeout(budget, attempt)
                .await
                .map_err(|_| timeout())?
        } else {
            attempt.await
        }
    }

    /// GET базового URL зеркала через доверенный шлюз ради `cf_clearance`.
    /// Успех — только если шлюз вернул именно clearance-cookie.
    async fn seed_gateway_clearance(
        &self,
        tracker: &TrackerConfig,
        mirror: &str,
        auth: &mut TrackerAuthContext,
    ) -> bool {
        let Some(gw_url) = auth.gateway_url.clone() else {
            return false;
        };
        let started = Instant::now();
        // Кандидаты seed-URL:
        // - Kinozal: главная страница clearance не выдаёт, только challenged browse.php;
        // - RuTracker: корень домена выдаёт clearance, который отклоняется на /forum/login.php (403),
        //   а seed через /forum/login.php подтверждённо проходит прямой POST логина (200);
        // - Остальным трекерам достаточно базового зеркала.
        let trimmed_mirror = mirror.trim_end_matches('/');
        let candidates: Vec<String> = match tracker.slug.as_str() {
            "kinozal" => vec![format!("{trimmed_mirror}/browse.php")],
            "rutracker" => vec![format!("{trimmed_mirror}/forum/login.php")],
            _ => vec![mirror.to_string()],
        };
        let mut resp = None;
        for target in candidates {
            let attempt = send_via_gateway(
                &auth.gateway_policy,
                &gw_url,
                auth.gateway_token.as_deref(),
                GatewayMethod::Get,
                &target,
                auth.cookie.as_deref(),
                90,
            )
            .await;
            match attempt {
                Ok(r)
                    if r.cookies
                        .as_deref()
                        .is_some_and(|c| c.contains("cf_clearance=")) =>
                {
                    resp = Some(r);
                    break;
                }
                _ => continue,
            }
        }
        let Some(resp) = resp else {
            auth.record_gateway(started.elapsed(), false);
            return false;
        };
        let Some(fresh) = resp.cookies.clone().filter(|c| c.contains("cf_clearance=")) else {
            auth.record_gateway(started.elapsed(), false);
            return false;
        };
        let merged = merge_cookie_headers(auth.cookie.as_deref(), &fresh);
        auth.cookie = Some(merged);
        // Refreshed-cookie в auth не пишем: сессия после логина сохраняется
        // вызывающим кодом из возвращённой login_once cookie (уже с
        // подмешанным cf_clearance), а seeded-значение без сессии могло бы
        // её перезатереть в success-ветке поиска.
        if let Some(ua) = resp.user_agent.clone() {
            auth.user_agent = Some(ua);
        }
        auth.record_gateway(started.elapsed(), true);
        self.push_log(
            "info",
            &tracker.slug,
            format!("Gateway clearance seeded before login retry via {mirror}"),
        )
        .await;
        true
    }

    fn build_auth_context(&self, tracker: &TrackerConfig) -> TrackerAuthContext {
        let manual_cookie = self.store.decrypt_opt(&tracker.cookie_enc);
        let session_cookie = self.store.decrypt_opt(&tracker.session_cookie_enc);
        let effective_cookie = match (manual_cookie, session_cookie) {
            (Some(manual), Some(session)) => {
                if let Some(clearance) = clearance_cookie_pair(Some(session.as_str()))
                    && clearance_cookie_pair(Some(manual.as_str())).is_none()
                {
                    Some(merge_cookie_headers(Some(manual.as_str()), &clearance))
                } else {
                    Some(manual)
                }
            }
            (Some(manual), None) => Some(manual),
            (None, Some(session)) => Some(session),
            (None, None) => None,
        };
        let gateway_token = self.store.decrypt_opt(&tracker.external_gateway_token_enc);
        TrackerAuthContext::with_user_agent(
            tracker.username.clone(),
            self.store.decrypt_opt(&tracker.password_enc),
            effective_cookie,
            tracker.session_user_agent.clone(),
            // При повреждённом токене нельзя молча отправлять запрос без авторизации.
            tracker.external_gateway_url.clone().filter(|_| {
                tracker.external_gateway_token_enc.is_none() || gateway_token.is_some()
            }),
            gateway_token,
        )
        .with_gateway_policy(self.store.gateway_policy.clone())
    }

    pub(crate) async fn active_cooldown(&self, tracker_id: u32) -> Option<(AccessState, u64)> {
        let guard = self.circuits.read().await;
        if let Some(st) = guard.get(&tracker_id)
            && let Some(until) = st.opened_until
        {
            let now = Instant::now();
            if now < until {
                return Some((
                    st.health.access_state,
                    until.duration_since(now).as_secs().max(1),
                ));
            }
        }
        None
    }

    async fn record_success(&self, tracker_id: u32, latency_ms: u64, mirror: &str) {
        let mut guard = self.circuits.write().await;
        let st = guard.entry(tracker_id).or_insert_with(|| CircuitState {
            health: TrackerHealthSnapshot::default(),
            opened_until: None,
            latency_sum_ms: 0,
            latency_samples: 0,
        });
        st.opened_until = None;
        st.latency_sum_ms = st.latency_sum_ms.saturating_add(latency_ms);
        st.latency_samples = st.latency_samples.saturating_add(1);
        st.health.status = "ok".to_string();
        st.health.access_state = AccessState::Available;
        st.health.last_http_status = Some(200);
        st.health.last_ok_at = Some(Utc::now());
        st.health.last_latency_ms = Some(latency_ms);
        st.health.avg_latency_ms = Some(st.latency_sum_ms / st.latency_samples.max(1));
        st.health.consecutive_failures = 0;
        st.health.last_error = None;
        st.health.retry_after_secs = None;
        st.health.active_mirror = Some(mirror.to_string());
        st.health.total_requests = st.health.total_requests.saturating_add(1);
    }

    async fn record_failure(&self, tracker_id: u32, err: &TransportError, mirror: Option<&str>) {
        let mut guard = self.circuits.write().await;
        let st = guard.entry(tracker_id).or_insert_with(|| CircuitState {
            health: TrackerHealthSnapshot::default(),
            opened_until: None,
            latency_sum_ms: 0,
            latency_samples: 0,
        });
        st.health.consecutive_failures += 1;
        st.health.total_requests = st.health.total_requests.saturating_add(1);
        st.health.total_failures = st.health.total_failures.saturating_add(1);
        st.health.last_error_at = Some(Utc::now());
        st.health.last_error = Some(err.message.clone());
        st.health.access_state = err.state;
        st.health.last_http_status = err.http_status;
        if let Some(m) = mirror {
            st.health.active_mirror = Some(m.to_string());
        }

        // Адаптивный cooldown по причине отказа
        if err.state == AccessState::RateLimited || err.retry_after_secs.is_some() {
            let secs = err.retry_after_secs.unwrap_or(60).clamp(5, 3600);
            st.opened_until = Some(Instant::now() + Duration::from_secs(secs));
            st.health.retry_after_secs = Some(secs);
            st.health.status = "circuit_open".to_string();
        } else if err.state.needs_manual_attention() && err.state != AccessState::SessionExpired {
            let secs = MANUAL_ATTENTION_COOLDOWN.as_secs();
            st.opened_until = Some(Instant::now() + MANUAL_ATTENTION_COOLDOWN);
            st.health.retry_after_secs = Some(secs);
            st.health.status = "circuit_open".to_string();
        } else if st.health.consecutive_failures >= CIRCUIT_BREAKER_THRESHOLD {
            let secs = CIRCUIT_BREAKER_COOLDOWN.as_secs();
            st.opened_until = Some(Instant::now() + CIRCUIT_BREAKER_COOLDOWN);
            st.health.retry_after_secs = Some(secs);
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
                let mut limits = self.limiters.write().await;
                if let Some((_, existing)) =
                    limits.get(&tracker_id).filter(|(rpm, _)| *rpm == rpm_safe)
                {
                    Arc::clone(existing)
                } else {
                    let quota = Quota::per_minute(NonZeroU32::new(rpm_safe).unwrap());
                    let new_lim = Arc::new(RateLimiter::direct(quota));
                    limits.insert(tracker_id, (rpm_safe, Arc::clone(&new_lim)));
                    new_lim
                }
            }
        };
        limiter.until_ready().await;
    }
}

fn compute_session_status(tracker: &TrackerConfig, state: AccessState) -> String {
    if state == AccessState::SessionExpired {
        return "expired".to_string();
    }
    if tracker.cookie_enc.is_some() {
        return "manual_cookie".to_string();
    }
    if tracker.session_cookie_enc.is_some() {
        return "active".to_string();
    }
    "none".to_string()
}

fn estimate_outcome_bytes(key: &str, outcome: &SearchOutcome) -> u32 {
    let mut bytes = key.len() + std::mem::size_of::<SearchOutcome>();
    for rel in &outcome.releases {
        bytes += std::mem::size_of::<TrackerRelease>()
            + rel.title.len()
            + rel.guid.len()
            + rel.indexer.len()
            + rel.info_url.as_ref().map_or(0, String::len)
            + rel.download_target.as_ref().map_or(0, String::len)
            + rel.magnet_url.as_ref().map_or(0, String::len)
            + rel.info_hash.as_ref().map_or(0, String::len);
    }
    for diag in &outcome.diagnostics {
        bytes += std::mem::size_of::<TrackerSearchDiagnostic>()
            + diag.slug.len()
            + diag.name.len()
            + diag.error.as_ref().map_or(0, String::len)
            + diag.mirror.as_ref().map_or(0, String::len);
    }
    bytes.clamp(128, u32::MAX as usize) as u32
}

fn append_feed_page(
    items: Vec<TrackerRelease>,
    prev_norm: Option<&str>,
    seen_guids: &mut std::collections::HashSet<String>,
    collected: &mut Vec<TrackerRelease>,
) -> (bool, usize) {
    let mut added = 0usize;
    for rel in items {
        let norm = normalize_listing_guid(&rel.guid);
        if let Some(target) = prev_norm
            && norm == target
        {
            return (true, added);
        }
        if seen_guids.insert(norm) {
            collected.push(rel);
            added += 1;
        }
    }
    (false, added)
}

pub(crate) fn sort_releases(releases: &mut [TrackerRelease]) {
    releases.sort_by(|a, b| {
        b.seeders
            .unwrap_or_default()
            .cmp(&a.seeders.unwrap_or_default())
            .then_with(|| b.size.unwrap_or_default().cmp(&a.size.unwrap_or_default()))
            .then_with(|| a.indexer_id.cmp(&b.indexer_id))
            .then_with(|| a.guid.cmp(&b.guid))
    });
}

fn apply_limit(outcome: &mut SearchOutcome, limit: usize) {
    if limit > 0 && outcome.releases.len() > limit {
        outcome.releases.truncate(limit);
    }
}

fn build_cache_key(req: &SearchRequest) -> String {
    let mut ids = req.indexer_ids.clone();
    if let Some(ids) = &mut ids {
        ids.sort_unstable();
        ids.dedup();
    }
    let mut cats = req.categories.clone();
    cats.sort_unstable();
    cats.dedup();
    format!(
        "q={:?}|imdb={:?}|ids={:?}|cats={:?}|dis={}|ignore={}|bypass={}",
        req.query.trim().to_ascii_lowercase(),
        req.imdb_id.as_deref().unwrap_or(""),
        ids,
        cats,
        req.include_disabled,
        req.ignore_cooldown,
        req.bypass_cache
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_engine() -> (Arc<SearchEngine>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("tws_engine_test_{}", uuid::Uuid::new_v4()));
        let store = Arc::new(
            StateStore::load_or_init(&dir, "unit-test-master-key-1234567890", None, 5, Vec::new())
                .unwrap(),
        );
        let history = Arc::new(ReleaseHistoryStore::open(&dir).unwrap());
        let engine = Arc::new(SearchEngine::new(
            store,
            history,
            None,
            HashMap::new(),
            60,
            16 * 1024 * 1024,
            5_000,
            4,
        ));
        (engine, dir)
    }

    #[tokio::test]
    async fn unavailable_pauses_search_and_preserves_long_retry_after() {
        let (engine, dir) = test_engine();
        let err = TransportError::new(AccessState::NetworkError, "HTTP 503")
            .with_status(503)
            .with_retry_after(1800);
        engine.record_failure(1, &err, None).await;
        let report = engine.probe_tracker_search(1, "fixture", false).await;
        assert!(report.diagnostics[0].skipped);
        let tracker = engine.store.get_tracker_by_id(1).await.unwrap();
        let health = engine.health_for(&tracker).await;
        assert_eq!(health.last_http_status, Some(503));
        assert!(health.retry_after_secs.unwrap() > 1700);
        assert_eq!(health.total_requests, 1);
        drop(engine);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn missing_credentials_are_reported_as_login_failure() {
        let (engine, dir) = test_engine();
        let report = engine.probe_tracker_search(4, "fixture", true).await;
        let diag = &report.diagnostics[0];
        assert!(!diag.ok);
        assert_eq!(diag.failure_stage, Some("login"));
        assert_eq!(diag.access_state, AccessState::AuthenticationRequired);
        let json = serde_json::to_value(diag).unwrap();
        assert_eq!(json["gateway_attempted"], false);
        assert_eq!(json["gateway_succeeded"], false);
        assert!(json["gateway_latency_ms"].is_null());
        drop(engine);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn expired_login_budget_skips_adapter_and_empty_session_fails_closed() {
        let (engine, dir) = test_engine();
        let tracker = engine.store.get_tracker_by_id(4).await.unwrap();
        let adapter = adapter_for_slug("rutor", &HashMap::new()).unwrap();
        let client = reqwest::Client::new();
        let mut auth = engine.build_auth_context(&tracker);
        auth.deadline = Some(Instant::now());
        let err = engine
            .login_once(
                adapter.as_ref(),
                &client,
                "http://localhost",
                &tracker,
                &mut auth,
            )
            .await
            .unwrap_err();
        assert!(err.to_string().contains("Истёк срок входа"));
        auth.deadline = None;
        let err = engine
            .login_once(
                adapter.as_ref(),
                &client,
                "http://localhost",
                &tracker,
                &mut auth,
            )
            .await
            .unwrap_err();
        assert_eq!(
            TransportError::from_anyhow(&err).state,
            AccessState::AuthenticationRequired
        );
        drop(engine);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn inflight_guard_cleans_up_on_drop_cancellation() {
        let map: Arc<StdMutex<HashMap<String, broadcast::Sender<SearchOutcome>>>> =
            Arc::new(StdMutex::new(HashMap::new()));
        let (tx, mut rx) = broadcast::channel(1);
        map.lock().unwrap().insert("k1".to_string(), tx);

        {
            let _guard = InflightGuard {
                inflight: Arc::clone(&map),
                key: "k1".to_string(),
                completed: false,
            };
            // Симулируем отмену задачи без вызова complete()
        }

        // Ключ удалён, подписчик сразу получает Closed, а не висит вечно
        assert!(map.lock().unwrap().get("k1").is_none());
        assert!(matches!(
            rx.try_recv(),
            Err(broadcast::error::TryRecvError::Closed)
        ));
    }

    #[tokio::test]
    async fn disabled_trackers_are_excluded_even_when_requested_explicitly() {
        let (engine, dir) = test_engine();
        // Kinozal (#4) по умолчанию выключен
        let outcome = engine
            .search(SearchRequest {
                query: "test".to_string(),
                imdb_id: None,
                categories: Vec::new(),
                indexer_ids: Some(vec![4]),
                include_disabled: false,
                ignore_cooldown: false,
                limit: 10,
                bypass_cache: true,
            })
            .await;

        assert!(outcome.diagnostics.is_empty());
        assert!(outcome.releases.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn adaptive_cooldown_activates_for_rate_limit_and_can_be_reset() {
        let (engine, dir) = test_engine();
        let err = TransportError::new(AccessState::RateLimited, "HTTP 429")
            .with_status(429)
            .with_retry_after(45);
        engine
            .record_failure(1, &err, Some("https://rutor.info"))
            .await;

        let tracker = engine.store.get_tracker_by_id(1).await.unwrap();
        let health = engine.health_for(&tracker).await;
        assert_eq!(health.status, "circuit_open");
        assert_eq!(health.access_state, AccessState::RateLimited);
        assert_eq!(health.last_http_status, Some(429));
        assert!(health.retry_after_secs.unwrap_or(0) > 0);

        engine.reset_circuit(1).await;
        let health_after = engine.health_for(&tracker).await;
        assert_eq!(health_after.status, "unknown");
        assert!(health_after.retry_after_secs.is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn bypass_cache_does_not_bypass_active_cooldown() {
        let (engine, dir) = test_engine();
        let err = TransportError::new(AccessState::RateLimited, "HTTP 429")
            .with_status(429)
            .with_retry_after(60);
        engine
            .record_failure(1, &err, Some("https://rutor.info"))
            .await;

        let outcome = engine
            .search(SearchRequest {
                query: "test".to_string(),
                imdb_id: None,
                categories: Vec::new(),
                indexer_ids: Some(vec![1]),
                include_disabled: false,
                ignore_cooldown: false,
                limit: 10,
                bypass_cache: true,
            })
            .await;

        assert_eq!(outcome.diagnostics.len(), 1);
        assert!(!outcome.diagnostics[0].ok);
        assert!(outcome.partial && outcome.diagnostics[0].skipped);
        assert_eq!(
            outcome.diagnostics[0].access_state,
            AccessState::RateLimited
        );
        assert!(
            outcome.diagnostics[0]
                .error
                .as_deref()
                .unwrap_or("")
                .contains("Rate limited")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cache_key_separates_categories_and_limit_does_not_change_key() {
        let base = SearchRequest {
            query: "Dune".to_string(),
            imdb_id: None,
            categories: vec![5000, 2000],
            indexer_ids: Some(vec![2, 1]),
            include_disabled: false,
            ignore_cooldown: false,
            limit: 10,
            bypass_cache: false,
        };
        let mut same_diff_order_and_limit = base.clone();
        same_diff_order_and_limit.categories = vec![2000, 5000, 5000];
        same_diff_order_and_limit.indexer_ids = Some(vec![1, 2]);
        same_diff_order_and_limit.limit = 200;
        assert_eq!(
            build_cache_key(&base),
            build_cache_key(&same_diff_order_and_limit)
        );

        let mut diff_cat = base.clone();
        diff_cat.categories = vec![5070];
        assert_ne!(build_cache_key(&base), build_cache_key(&diff_cat));
    }

    #[tokio::test]
    async fn skips_non_imdb_trackers_on_imdb_only_queries() {
        let (engine, dir) = test_engine();
        // NNMClub (#2) и BigFANGroup (#3) имеют supports_imdb = false
        let outcome = engine
            .search(SearchRequest {
                query: String::new(),
                imdb_id: Some("tt1234567".to_string()),
                categories: Vec::new(),
                indexer_ids: Some(vec![2, 3]),
                include_disabled: false,
                ignore_cooldown: false,
                limit: 50,
                bypass_cache: true,
            })
            .await;

        assert!(!outcome.partial);
        assert!(outcome.releases.is_empty());
        assert_eq!(outcome.diagnostics.len(), 2);
        for d in &outcome.diagnostics {
            assert!(d.ok);
            assert!(d.skipped);
            assert_eq!(d.failure_stage, Some("unsupported_imdb"));
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
