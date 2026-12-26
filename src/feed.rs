use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::Serialize;
use tokio::sync::{Mutex, RwLock};

use crate::engine::SearchEngine;
use crate::history::{FeedCheckpoint, ReleaseHistoryStore};
use crate::storage::StateStore;

const PER_TRACKER_FEED_LIMIT: usize = 100;

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedEngineStatus {
    pub enabled: bool,
    pub interval_secs: u64,
    pub running: bool,
    pub runs_total: u64,
    pub last_run_at: Option<DateTime<Utc>>,
    pub next_run_at: Option<DateTime<Utc>>,
    pub last_fetched_releases: usize,
    pub last_trackers_ok: usize,
    pub last_trackers_total: usize,
    pub last_error: Option<String>,
    pub checkpoints: Vec<FeedCheckpoint>,
}

/// Автономный Tracker Feed Engine:
/// опрашивает каждый включённый трекер напрямую через `adapter.fetch_latest()`
/// (в хронологическом порядке, без сортировки по сидерам и без обрезки общим лимитом поиска),
/// поддерживает индивидуальные интервалы `feed_interval_secs` и хранит чекпоинты в SQLite (`feed_checkpoints`).
pub struct TrackerFeedEngine {
    engine: Arc<SearchEngine>,
    store: Arc<StateStore>,
    history: Arc<ReleaseHistoryStore>,
    interval_secs: u64,
    status: RwLock<FeedEngineStatus>,
    run_lock: Mutex<()>,
}

impl TrackerFeedEngine {
    pub fn spawn(
        engine: Arc<SearchEngine>,
        store: Arc<StateStore>,
        history: Arc<ReleaseHistoryStore>,
        interval_secs: u64,
    ) -> Arc<Self> {
        let enabled = interval_secs >= 60;
        let next_run_at = if enabled {
            Some(Utc::now() + chrono::Duration::seconds(60.min(interval_secs) as i64))
        } else {
            None
        };
        let initial_checkpoints = history.list_feed_checkpoints();
        let feed = Arc::new(Self {
            engine,
            store,
            history,
            interval_secs,
            status: RwLock::new(FeedEngineStatus {
                enabled,
                interval_secs,
                next_run_at,
                checkpoints: initial_checkpoints,
                ..Default::default()
            }),
            run_lock: Mutex::new(()),
        });

        if enabled {
            let bg = Arc::clone(&feed);
            tokio::spawn(async move {
                // Первый прогон через 60с после старта, чтобы не нагружать холодный запуск
                tokio::time::sleep(Duration::from_secs(60.min(bg.interval_secs))).await;
                loop {
                    let _ = bg.run_scheduled(false).await;
                    let tick = 60.min(bg.interval_secs);
                    let next = Utc::now() + chrono::Duration::seconds(tick as i64);
                    bg.status.write().await.next_run_at = Some(next);
                    tokio::time::sleep(Duration::from_secs(tick)).await;
                }
            });
        }

        feed
    }

    pub async fn status(&self) -> FeedEngineStatus {
        let mut snap = self.status.read().await.clone();
        snap.checkpoints = self.history.list_feed_checkpoints_async().await;
        snap
    }

    /// Принудительный прогон всех включённых трекеров (кнопка «Запустить опрос сейчас» в админке).
    pub async fn run_once(&self) -> FeedEngineStatus {
        self.run_scheduled(true).await
    }

    async fn run_scheduled(&self, force_all: bool) -> FeedEngineStatus {
        let Ok(_guard) = self.run_lock.try_lock() else {
            return self.status().await;
        };

        let existing_cps: HashMap<u32, FeedCheckpoint> = self
            .history
            .list_feed_checkpoints_async()
            .await
            .into_iter()
            .map(|c| (c.tracker_id, c))
            .collect();

        let now = Utc::now();
        let all_trackers = self.store.trackers().await;
        let due_trackers: Vec<_> = all_trackers
            .into_iter()
            .filter(|t| t.enabled)
            .filter(|t| {
                if force_all {
                    return true;
                }
                let eff_interval = t
                    .feed_interval_secs
                    .unwrap_or(self.interval_secs)
                    .max(60);
                let Some(cp) = existing_cps.get(&t.id) else {
                    return true;
                };
                let Some(ref last_run_str) = cp.last_run_at else {
                    return true;
                };
                DateTime::parse_from_rfc3339(last_run_str)
                    .map(|dt| (now - dt.with_timezone(&Utc)).num_seconds() >= eff_interval as i64)
                    .unwrap_or(true)
            })
            .collect();

        if due_trackers.is_empty() {
            return self.status().await;
        }

        {
            let mut st = self.status.write().await;
            st.running = true;
            st.last_error = None;
        }

        let total_count = due_trackers.len();
        let mut ok_count = 0usize;
        let mut total_fetched = 0usize;
        let mut errors: Vec<String> = Vec::new();

        for tracker in due_trackers {
            let tid = tracker.id;
            let slug = tracker.slug.clone();
            let name = tracker.name.clone();
            let (items, diag) = self
                .engine
                .poll_tracker_latest(tracker, PER_TRACKER_FEED_LIMIT)
                .await;

            let run_ts = Utc::now().to_rfc3339();
            let top_guid = items.first().map(|r| r.guid.clone());
            let fetched_n = items.len();

            if diag.ok {
                ok_count += 1;
                total_fetched += fetched_n;
                if !items.is_empty() {
                    self.engine.enqueue_history_batch(items);
                }
            } else {
                let err_text = diag
                    .error
                    .clone()
                    .unwrap_or_else(|| "Unknown feed error".to_string());
                errors.push(format!("{name}: {err_text}"));
            }

            let cp = FeedCheckpoint {
                tracker_id: tid,
                slug,
                last_run_at: Some(run_ts.clone()),
                last_ok_at: if diag.ok { Some(run_ts) } else { None },
                last_top_guid: top_guid,
                last_fetched: fetched_n,
                last_error: if diag.ok { None } else { diag.error },
            };
            let hist = Arc::clone(&self.history);
            let _ = tokio::task::spawn_blocking(move || {
                let _ = hist.save_feed_checkpoint(&cp);
            })
            .await;
        }

        let summary_error = if errors.is_empty() {
            None
        } else {
            Some(errors.join("; "))
        };

        let checkpoints = self.history.list_feed_checkpoints_async().await;
        let snap = {
            let mut st = self.status.write().await;
            st.running = false;
            st.runs_total = st.runs_total.saturating_add(1);
            st.last_run_at = Some(Utc::now());
            st.last_fetched_releases = total_fetched;
            st.last_trackers_ok = ok_count;
            st.last_trackers_total = total_count;
            st.last_error = summary_error.clone();
            st.checkpoints = checkpoints;
            if self.interval_secs >= 60 {
                st.next_run_at =
                    Some(Utc::now() + chrono::Duration::seconds(60.min(self.interval_secs) as i64));
            }
            st.clone()
        };

        let log_level = if summary_error.is_some() { "warn" } else { "info" };
        self.engine
            .push_log(
                log_level,
                "feed",
                match summary_error {
                    Some(err) => format!(
                        "Feed poll finished with warnings: {total_fetched} releases from {ok_count}/{total_count} trackers ({err})"
                    ),
                    None => format!(
                        "Feed poll finished: {total_fetched} releases from {ok_count}/{total_count} trackers"
                    ),
                },
            )
            .await;

        snap
    }
}
