use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::Serialize;
use tokio::sync::{Mutex, RwLock};

use crate::engine::SearchEngine;
use crate::models::SearchRequest;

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
}

/// Автономный Tracker Feed Engine:
/// периодически собирает свежие раздачи с включённых трекеров (страницы последних публикаций)
/// и автоматически наполняет SQLite WAL (`history.db`), события `/api/tws/v1/changes` и Webhooks.
pub struct TrackerFeedEngine {
    engine: Arc<SearchEngine>,
    interval_secs: u64,
    status: RwLock<FeedEngineStatus>,
    run_lock: Mutex<()>,
}

impl TrackerFeedEngine {
    pub fn spawn(engine: Arc<SearchEngine>, interval_secs: u64) -> Arc<Self> {
        let enabled = interval_secs >= 60;
        let next_run_at = if enabled {
            Some(Utc::now() + chrono::Duration::seconds(interval_secs as i64))
        } else {
            None
        };
        let feed = Arc::new(Self {
            engine,
            interval_secs,
            status: RwLock::new(FeedEngineStatus {
                enabled,
                interval_secs,
                next_run_at,
                ..Default::default()
            }),
            run_lock: Mutex::new(()),
        });

        if enabled {
            let bg = Arc::clone(&feed);
            tokio::spawn(async move {
                // Первый фоновый прогон через 60с после старта, чтобы не нагружать холодный старт
                tokio::time::sleep(Duration::from_secs(60.min(bg.interval_secs))).await;
                loop {
                    let _ = bg.run_once().await;
                    let next = Utc::now() + chrono::Duration::seconds(bg.interval_secs as i64);
                    bg.status.write().await.next_run_at = Some(next);
                    tokio::time::sleep(Duration::from_secs(bg.interval_secs)).await;
                }
            });
        }

        feed
    }

    pub async fn status(&self) -> FeedEngineStatus {
        self.status.read().await.clone()
    }

    /// Выполняет один цикл сбора последних раздач со всех включённых трекеров.
    pub async fn run_once(&self) -> FeedEngineStatus {
        let Ok(_guard) = self.run_lock.try_lock() else {
            return self.status().await;
        };

        {
            let mut st = self.status.write().await;
            st.running = true;
            st.last_error = None;
        }

        let outcome = self
            .engine
            .search(SearchRequest {
                query: String::new(),
                imdb_id: None,
                categories: Vec::new(),
                indexer_ids: None,
                include_disabled: false,
                ignore_cooldown: false,
                limit: 300,
                bypass_cache: true,
            })
            .await;

        let ok_count = outcome.diagnostics.iter().filter(|d| d.ok).count();
        let total_count = outcome.diagnostics.len();
        let fetched = outcome.releases.len();

        let snap = {
            let mut st = self.status.write().await;
            st.running = false;
            st.runs_total = st.runs_total.saturating_add(1);
            st.last_run_at = Some(Utc::now());
            st.last_fetched_releases = fetched;
            st.last_trackers_ok = ok_count;
            st.last_trackers_total = total_count;
            if self.interval_secs >= 60 {
                st.next_run_at =
                    Some(Utc::now() + chrono::Duration::seconds(self.interval_secs as i64));
            }
            st.clone()
        };

        self.engine
            .push_log(
                "info",
                "feed",
                format!(
                    "Feed poll finished: {fetched} releases from {ok_count}/{total_count} trackers"
                ),
            )
            .await;

        snap
    }
}
