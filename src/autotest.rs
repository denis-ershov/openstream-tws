use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde::Serialize;
use tokio::sync::{Mutex, Notify, RwLock};

use crate::engine::SearchEngine;
use crate::models::{AutoTestConfig, TrackerConfig};
use crate::storage::StateStore;
use crate::transport::AccessState;

const AUTOTEST_HISTORY_CAPACITY: usize = 20;
const INITIAL_DELAY_SECS: u64 = 25;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoTestTrackerResult {
    pub tracker_id: u32,
    pub slug: String,
    pub name: String,
    pub ok: bool,
    pub skipped: bool,
    pub access_state: AccessState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub http_status: Option<u16>,
    pub latency_ms: u64,
    pub sample_count: usize,
    pub via_gateway: bool,
    pub gateway_attempted: bool,
    pub gateway_succeeded: bool,
    pub gateway_latency_ms: Option<u64>,
    pub failure_stage: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mirror: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub consecutive_failures: u32,
    pub auto_disabled: bool,
    pub checked_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoTestRunSummary {
    pub started_at: DateTime<Utc>,
    pub duration_ms: u64,
    pub mode: String,
    pub trigger: String, // "scheduled" | "manual"
    pub passed: usize,
    pub failed: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoTestStatus {
    pub config: AutoTestConfig,
    pub running: bool,
    pub runs_total: u64,
    pub last_run_at: Option<DateTime<Utc>>,
    pub next_run_at: Option<DateTime<Utc>>,
    pub last_duration_ms: u64,
    pub last_passed: usize,
    pub last_failed: usize,
    pub last_results: Vec<AutoTestTrackerResult>,
    pub history: Vec<AutoTestRunSummary>,
}

struct InnerState {
    config: AutoTestConfig,
    running: bool,
    runs_total: u64,
    last_run_at: Option<DateTime<Utc>>,
    next_run_at: Option<DateTime<Utc>>,
    last_duration_ms: u64,
    last_passed: usize,
    last_failed: usize,
    last_results: Vec<AutoTestTrackerResult>,
    consecutive_failures: HashMap<u32, u32>,
    history: VecDeque<AutoTestRunSummary>,
}

/// Настраиваемый фоновый автотест трекеров (`TrackerAutoTester`):
/// - поддерживает 2 режима: `"search"` (тестовый поиск) и `"diagnose"` (проверка зеркал + поиска + External Gateway),
/// - настраивается на лету из Admin UI / API и сохраняется в `state.json`,
/// - умеет автоматически перелогиниваться при `SessionExpired` и опционально отключать трекер после N провалов подряд.
pub struct TrackerAutoTester {
    engine: Arc<SearchEngine>,
    store: Arc<StateStore>,
    state: RwLock<InnerState>,
    run_lock: Mutex<()>,
    config_notify: Notify,
}

impl TrackerAutoTester {
    pub fn spawn(
        engine: Arc<SearchEngine>,
        store: Arc<StateStore>,
        initial_config: AutoTestConfig,
    ) -> Arc<Self> {
        Self::spawn_with_initial_delay(engine, store, initial_config, INITIAL_DELAY_SECS)
    }

    pub fn spawn_with_initial_delay(
        engine: Arc<SearchEngine>,
        store: Arc<StateStore>,
        initial_config: AutoTestConfig,
        initial_delay_secs: u64,
    ) -> Arc<Self> {
        let cfg = initial_config.sanitized();
        let next_run_at = if cfg.enabled {
            Some(Utc::now() + chrono::Duration::seconds(initial_delay_secs as i64))
        } else {
            None
        };

        let tester = Arc::new(Self {
            engine,
            store,
            state: RwLock::new(InnerState {
                config: cfg,
                running: false,
                runs_total: 0,
                last_run_at: None,
                next_run_at,
                last_duration_ms: 0,
                last_passed: 0,
                last_failed: 0,
                last_results: Vec::new(),
                consecutive_failures: HashMap::new(),
                history: VecDeque::with_capacity(AUTOTEST_HISTORY_CAPACITY),
            }),
            run_lock: Mutex::new(()),
            config_notify: Notify::new(),
        });

        let bg = Arc::clone(&tester);
        tokio::spawn(async move {
            let mut first_cycle = true;
            loop {
                let (enabled, interval_secs) = {
                    let guard = bg.state.read().await;
                    (
                        guard.config.enabled,
                        guard.config.interval_mins.clamp(5, 1440) * 60,
                    )
                };

                if !enabled {
                    bg.state.write().await.next_run_at = None;
                    bg.config_notify.notified().await;
                    first_cycle = false;
                    continue;
                }

                let wait_secs = if first_cycle {
                    first_cycle = false;
                    initial_delay_secs.min(interval_secs)
                } else {
                    interval_secs
                };
                bg.state.write().await.next_run_at =
                    Some(Utc::now() + chrono::Duration::seconds(wait_secs as i64));

                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(wait_secs)) => {
                        let still_enabled = bg.state.read().await.config.enabled;
                        if still_enabled {
                            let _ = bg.run_internal("scheduled", false).await;
                        }
                    }
                    _ = bg.config_notify.notified() => {
                        // Конфигурация изменена из админки — пересчитываем расписание
                    }
                }
            }
        });

        tester
    }

    pub async fn status(&self) -> AutoTestStatus {
        let guard = self.state.read().await;
        AutoTestStatus {
            config: guard.config.clone(),
            running: guard.running,
            runs_total: guard.runs_total,
            last_run_at: guard.last_run_at,
            next_run_at: guard.next_run_at,
            last_duration_ms: guard.last_duration_ms,
            last_passed: guard.last_passed,
            last_failed: guard.last_failed,
            last_results: guard.last_results.clone(),
            history: guard.history.iter().cloned().collect(),
        }
    }

    /// Сохраняет новую конфигурацию в `state.json` и мгновенно перепланирует фоновый цикл.
    pub async fn update_config(&self, next_cfg: AutoTestConfig) -> anyhow::Result<AutoTestStatus> {
        let saved = self.store.save_auto_test_config(next_cfg).await?;
        {
            let mut guard = self.state.write().await;
            guard.config = saved.clone();
            guard.next_run_at = if saved.enabled {
                Some(Utc::now() + chrono::Duration::minutes(saved.interval_mins as i64))
            } else {
                None
            };
        }
        self.config_notify.notify_one();
        self.engine
            .push_log(
                "info",
                "autotest",
                format!(
                    "Auto-test settings updated: enabled={}, interval={}m, mode={}, query='{}'",
                    saved.enabled, saved.interval_mins, saved.mode, saved.test_query
                ),
            )
            .await;
        Ok(self.status().await)
    }

    /// Ручной немедленный запуск автотеста (кнопка «Запустить автотест» в админке).
    pub async fn run_now(&self, ignore_cooldown: bool) -> AutoTestStatus {
        self.run_internal("manual", ignore_cooldown).await
    }

    async fn run_internal(&self, trigger: &str, ignore_cooldown: bool) -> AutoTestStatus {
        let Ok(_guard) = self.run_lock.try_lock() else {
            return self.status().await;
        };

        let cfg = {
            let mut guard = self.state.write().await;
            guard.running = true;
            guard.config.clone()
        };

        let started_dt = Utc::now();
        let started = Instant::now();

        let all_trackers = self.store.trackers().await;
        let selected: Vec<TrackerConfig> = all_trackers
            .into_iter()
            .filter(|t| {
                if !cfg.tracker_ids.is_empty() {
                    cfg.tracker_ids.contains(&t.id) && (cfg.include_disabled || t.enabled)
                } else {
                    cfg.include_disabled || t.enabled
                }
            })
            .collect();

        let mut results = Vec::with_capacity(selected.len());
        let mut passed = 0usize;
        let mut failed = 0usize;

        for (idx, tracker) in selected.into_iter().enumerate() {
            if idx > 0 {
                // Щадящая пауза между трекерами, чтобы не создавать сетевых пиков
                tokio::time::sleep(Duration::from_millis(250)).await;
            }

            let mut item = self
                .check_single_tracker(&tracker, &cfg, ignore_cooldown)
                .await;

            // Опциональный авто-перелогин при SessionExpired
            if !item.skipped
                && !item.ok
                && tracker.cookie_enc.is_none()
                && cfg.auto_relogin_on_expired
                && item.access_state == AccessState::SessionExpired
                && tracker.username.is_some()
                && tracker.password_enc.is_some()
                && self.engine.relogin_tracker(tracker.id).await.is_ok()
            {
                item = self.check_single_tracker(&tracker, &cfg, true).await;
            }

            if item.skipped {
                item.consecutive_failures = self
                    .state
                    .read()
                    .await
                    .consecutive_failures
                    .get(&tracker.id)
                    .copied()
                    .unwrap_or_default();
                results.push(item);
                continue;
            }
            let consec = {
                let mut guard = self.state.write().await;
                let entry = guard.consecutive_failures.entry(tracker.id).or_insert(0);
                if item.ok {
                    *entry = 0;
                    0
                } else {
                    *entry = entry.saturating_add(1);
                    *entry
                }
            };
            item.consecutive_failures = consec;

            // Опциональное авто-отключение трекера при достижении порога последовательных провалов
            if !item.ok
                && tracker.enabled
                && cfg.auto_disable_after_failures > 0
                && consec >= cfg.auto_disable_after_failures
                && self
                    .store
                    .update_tracker(tracker.id, |t, _| {
                        t.enabled = false;
                        Ok(())
                    })
                    .await
                    .is_ok()
            {
                item.auto_disabled = true;
                self.engine.invalidate_cache().await;
                self.engine
                    .push_log(
                        "warn",
                        "autotest",
                        format!(
                            "Tracker '{}' auto-disabled after {} consecutive auto-test failures",
                            tracker.name, consec
                        ),
                    )
                    .await;
            }

            if item.ok {
                passed += 1;
            } else {
                failed += 1;
            }
            results.push(item);
        }

        let duration_ms = started.elapsed().as_millis() as u64;
        let total = results.len();
        let summary = AutoTestRunSummary {
            started_at: started_dt,
            duration_ms,
            mode: cfg.mode.clone(),
            trigger: trigger.to_string(),
            passed,
            failed,
            total,
        };

        {
            let mut guard = self.state.write().await;
            guard.running = false;
            guard.runs_total = guard.runs_total.saturating_add(1);
            guard.last_run_at = Some(Utc::now());
            guard.last_duration_ms = duration_ms;
            guard.last_passed = passed;
            guard.last_failed = failed;
            guard.last_results = results;
            if guard.history.len() >= AUTOTEST_HISTORY_CAPACITY {
                guard.history.pop_back();
            }
            guard.history.push_front(summary);
            if guard.config.enabled {
                guard.next_run_at =
                    Some(Utc::now() + chrono::Duration::minutes(guard.config.interval_mins as i64));
            }
        }

        let level = if failed > 0 { "warn" } else { "info" };
        self.engine
            .push_log(
                level,
                "autotest",
                format!(
                    "Auto-test ({trigger}, mode={}) finished in {duration_ms}ms: {passed}/{total} healthy ({failed} failed)",
                    cfg.mode
                ),
            )
            .await;

        self.status().await
    }

    async fn check_single_tracker(
        &self,
        tracker: &TrackerConfig,
        cfg: &AutoTestConfig,
        ignore_cooldown: bool,
    ) -> AutoTestTrackerResult {
        if cfg.mode == "diagnose" {
            if !ignore_cooldown
                && let Some((state, remaining)) = self.engine.active_cooldown(tracker.id).await
            {
                return AutoTestTrackerResult {
                    tracker_id: tracker.id,
                    slug: tracker.slug.clone(),
                    name: tracker.name.clone(),
                    ok: false,
                    skipped: true,
                    access_state: state,
                    http_status: None,
                    latency_ms: 0,
                    sample_count: 0,
                    via_gateway: false,
                    gateway_attempted: false,
                    gateway_succeeded: false,
                    gateway_latency_ms: None,
                    failure_stage: Some("cooldown"),
                    mirror: None,
                    error: Some(format!("Пауза ещё {remaining} с")),
                    consecutive_failures: 0,
                    auto_disabled: false,
                    checked_at: Utc::now(),
                };
            }
            let started = Instant::now();
            match self.engine.diagnose_tracker(tracker.id).await {
                Ok(report) => {
                    let best_mirror = report.mirrors.iter().find(|m| {
                        let direct_ok = m.search_access_state.unwrap_or(m.access_state)
                            == AccessState::Available;
                        let gw_ok = m.gateway_access_state == Some(AccessState::Available);
                        direct_ok || gw_ok
                    });

                    if let Some(m) = best_mirror {
                        let via_gw = m.search_access_state.unwrap_or(m.access_state)
                            != AccessState::Available;
                        AutoTestTrackerResult {
                            skipped: false,
                            tracker_id: tracker.id,
                            slug: tracker.slug.clone(),
                            name: tracker.name.clone(),
                            ok: true,
                            access_state: AccessState::Available,
                            http_status: if via_gw {
                                m.gateway_http_status
                            } else {
                                if m.search_access_state.is_some() {
                                    m.search_http_status
                                } else {
                                    m.http_status
                                }
                            },
                            latency_ms: if via_gw {
                                m.gateway_latency_ms
                            } else {
                                m.search_latency_ms
                            }
                            .unwrap_or(m.latency_ms),
                            sample_count: 0,
                            via_gateway: via_gw,
                            gateway_attempted: m.gateway_tested,
                            gateway_succeeded: m.gateway_access_state
                                == Some(AccessState::Available),
                            gateway_latency_ms: m.gateway_latency_ms,
                            failure_stage: None,
                            mirror: Some(m.mirror.clone()),
                            error: None,
                            consecutive_failures: 0,
                            auto_disabled: false,
                            checked_at: Utc::now(),
                        }
                    } else {
                        let first = report.mirrors.first();
                        let state = first
                            .map(|m| m.search_access_state.unwrap_or(m.access_state))
                            .unwrap_or(AccessState::NetworkError);
                        let err = first
                            .and_then(|m| {
                                m.search_error
                                    .clone()
                                    .or_else(|| m.error.clone())
                                    .or_else(|| m.gateway_error.clone())
                            })
                            .or_else(|| Some("No accessible mirrors".to_string()));
                        AutoTestTrackerResult {
                            skipped: false,
                            tracker_id: tracker.id,
                            slug: tracker.slug.clone(),
                            name: tracker.name.clone(),
                            ok: false,
                            access_state: state,
                            http_status: first.and_then(|m| {
                                if m.search_access_state.is_some() {
                                    m.search_http_status
                                } else {
                                    m.http_status
                                }
                            }),
                            latency_ms: first
                                .map(|m| m.search_latency_ms.unwrap_or(m.latency_ms))
                                .unwrap_or_else(|| started.elapsed().as_millis() as u64),
                            sample_count: 0,
                            via_gateway: false,
                            gateway_attempted: first.is_some_and(|m| m.gateway_tested),
                            gateway_succeeded: false,
                            gateway_latency_ms: first.and_then(|m| m.gateway_latency_ms),
                            failure_stage: Some("diagnose"),
                            mirror: first.map(|m| m.mirror.clone()),
                            error: err,
                            consecutive_failures: 0,
                            auto_disabled: false,
                            checked_at: Utc::now(),
                        }
                    }
                }
                Err(err) => AutoTestTrackerResult {
                    skipped: false,
                    tracker_id: tracker.id,
                    slug: tracker.slug.clone(),
                    name: tracker.name.clone(),
                    ok: false,
                    access_state: AccessState::NetworkError,
                    http_status: None,
                    latency_ms: started.elapsed().as_millis() as u64,
                    sample_count: 0,
                    via_gateway: false,
                    gateway_attempted: false,
                    gateway_succeeded: false,
                    gateway_latency_ms: None,
                    failure_stage: Some("diagnose"),
                    mirror: None,
                    error: Some(err.to_string()),
                    consecutive_failures: 0,
                    auto_disabled: false,
                    checked_at: Utc::now(),
                },
            }
        } else {
            // Режим "search": лёгкая проверка трекера (максимум 1 раздача, без массовой записи в SQLite history)
            let outcome = self
                .engine
                .probe_tracker_search(tracker.id, &cfg.test_query, ignore_cooldown)
                .await;
            let diag = outcome.diagnostics.into_iter().next();
            match diag {
                Some(d) => AutoTestTrackerResult {
                    skipped: d.skipped,
                    tracker_id: d.indexer_id,
                    slug: d.slug,
                    name: d.name,
                    ok: d.ok,
                    access_state: d.access_state,
                    http_status: d.http_status,
                    latency_ms: d.latency_ms,
                    sample_count: outcome.releases.len(),
                    via_gateway: d.via_gateway,
                    gateway_attempted: d.gateway.gateway_attempted,
                    gateway_succeeded: d.gateway.gateway_succeeded,
                    gateway_latency_ms: d.gateway.gateway_latency_ms,
                    failure_stage: d.failure_stage,
                    mirror: d.mirror,
                    error: d.error,
                    consecutive_failures: 0,
                    auto_disabled: false,
                    checked_at: Utc::now(),
                },
                None => AutoTestTrackerResult {
                    skipped: false,
                    tracker_id: tracker.id,
                    slug: tracker.slug.clone(),
                    name: tracker.name.clone(),
                    ok: false,
                    access_state: AccessState::Unknown,
                    http_status: None,
                    latency_ms: outcome.total_latency_ms,
                    sample_count: 0,
                    via_gateway: false,
                    gateway_attempted: false,
                    gateway_succeeded: false,
                    gateway_latency_ms: None,
                    failure_stage: Some("search"),
                    mirror: None,
                    error: Some("Tracker returned no diagnostic".to_string()),
                    consecutive_failures: 0,
                    auto_disabled: false,
                    checked_at: Utc::now(),
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::ReleaseHistoryStore;

    #[test]
    fn sanitizes_autotest_config_bounds() {
        let cfg = AutoTestConfig {
            enabled: true,
            interval_mins: 1,
            mode: "INVALID".to_string(),
            test_query: "   ".to_string(),
            include_disabled: false,
            auto_relogin_on_expired: true,
            auto_disable_after_failures: 99,
            tracker_ids: vec![5, 1, 5, 2],
        }
        .sanitized();

        assert_eq!(cfg.interval_mins, 5);
        assert_eq!(cfg.mode, "search");
        assert_eq!(cfg.test_query, "2026");
        assert_eq!(cfg.auto_disable_after_failures, 20);
        assert_eq!(cfg.tracker_ids, vec![1, 2, 5]);
    }

    #[tokio::test]
    async fn updates_config_persists_and_auto_disables_failing_tracker_at_threshold() {
        let dir = std::env::temp_dir().join(format!("tws_autotest_{}", uuid::Uuid::new_v4()));
        let store = Arc::new(
            StateStore::load_or_init(
                &dir,
                "autotest-master-key-0123456789abcdef",
                None,
                3,
                Vec::new(),
            )
            .unwrap(),
        );
        // Оставляем один трекер #1 с заведомо пустым списком зеркал, чтобы тест не ходил в сеть и гарантированно падал
        store
            .update_tracker(1, |t, _| {
                t.enabled = true;
                t.mirrors = Vec::new();
                Ok(())
            })
            .await
            .unwrap();

        let history = Arc::new(ReleaseHistoryStore::open(&dir).unwrap());
        let engine = Arc::new(SearchEngine::new(
            Arc::clone(&store),
            history,
            None,
            HashMap::new(),
            60,
            16 * 1024 * 1024,
            3_000,
            2,
        ));

        let init_cfg = AutoTestConfig {
            enabled: false,
            interval_mins: 15,
            mode: "search".to_string(),
            test_query: "2026".to_string(),
            include_disabled: false,
            auto_relogin_on_expired: false,
            auto_disable_after_failures: 2,
            tracker_ids: vec![1],
        };
        let tester =
            TrackerAutoTester::spawn(Arc::clone(&engine), Arc::clone(&store), init_cfg.clone());
        let saved_st = tester.update_config(init_cfg).await.unwrap();
        assert_eq!(saved_st.config.auto_disable_after_failures, 2);

        // 1-й провал: трекер ещё включён
        let st1 = tester.run_now(true).await;
        assert_eq!(st1.last_failed, 1);
        assert_eq!(st1.last_results[0].consecutive_failures, 1);
        assert!(!st1.last_results[0].auto_disabled);
        assert!(store.get_tracker_by_id(1).await.unwrap().enabled);

        // 2-й провал подряд: трекер автоматически отключён!
        let st2 = tester.run_now(true).await;
        assert_eq!(st2.runs_total, 2);
        assert_eq!(st2.history.len(), 2);
        assert_eq!(st2.last_results[0].consecutive_failures, 2);
        assert!(st2.last_results[0].auto_disabled);
        assert!(!store.get_tracker_by_id(1).await.unwrap().enabled);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
