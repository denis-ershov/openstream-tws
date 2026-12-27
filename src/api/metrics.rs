use axum::extract::{Query, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use chrono::Utc;
use serde::Deserialize;

use crate::api::AppState;

#[derive(Debug, Deserialize)]
pub struct MetricsQuery {
    pub apikey: Option<String>,
}

/// `GET /metrics` — Prometheus Exposition Format 0.0.4 (защищён API-ключом или сессией администратора).
pub async fn prometheus_metrics(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<MetricsQuery>,
) -> Response {
    let authed = state
        .verify_api_auth_scoped(&headers, q.apikey.as_deref(), Some("read_trackers"))
        .await
        || state.verify_admin_session(&headers).await.is_some();

    if !authed {
        return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    }

    let uptime = (Utc::now() - state.engine.started_at())
        .num_seconds()
        .max(0);
    let cache_entries = state.engine.cache_entry_count();
    let (cache_hits, cache_misses) = state.engine.cache_stats();
    let history = state.history.stats_async().await;
    let outbox = state.history.webhook_outbox_stats_async().await;
    let history_dropped = state.engine.history_dropped_batches();
    let feed = state.feed.status().await;
    let autotest = state.autotest.status().await;
    let trackers = state.store.trackers().await;

    let mut out = String::with_capacity(2048);
    out.push_str("# HELP tws_info Build information for OpenStream TWS.\n");
    out.push_str("# TYPE tws_info gauge\n");
    out.push_str(&format!(
        "tws_info{{version=\"{}\"}} 1\n",
        env!("CARGO_PKG_VERSION")
    ));

    out.push_str("# HELP tws_uptime_seconds Process uptime in seconds.\n");
    out.push_str("# TYPE tws_uptime_seconds gauge\n");
    out.push_str(&format!("tws_uptime_seconds {uptime}\n"));

    out.push_str("# HELP tws_cache_entries Number of cached search outcomes.\n");
    out.push_str("# TYPE tws_cache_entries gauge\n");
    out.push_str(&format!("tws_cache_entries {cache_entries}\n"));

    out.push_str("# HELP tws_cache_hits_total Total search cache hits.\n");
    out.push_str("# TYPE tws_cache_hits_total counter\n");
    out.push_str(&format!("tws_cache_hits_total {cache_hits}\n"));

    out.push_str("# HELP tws_cache_misses_total Total search cache misses.\n");
    out.push_str("# TYPE tws_cache_misses_total counter\n");
    out.push_str(&format!("tws_cache_misses_total {cache_misses}\n"));

    out.push_str("# HELP tws_history_releases_total Total unique releases stored in SQLite.\n");
    out.push_str("# TYPE tws_history_releases_total gauge\n");
    out.push_str(&format!(
        "tws_history_releases_total {}\n",
        history.tracked_releases
    ));

    out.push_str("# HELP tws_history_events_total Total release change events recorded.\n");
    out.push_str("# TYPE tws_history_events_total counter\n");
    out.push_str(&format!(
        "tws_history_events_total {}\n",
        history.total_events
    ));

    out.push_str("# HELP tws_history_dropped_batches_total Batches dropped due to history writer backpressure.\n");
    out.push_str("# TYPE tws_history_dropped_batches_total counter\n");
    out.push_str(&format!(
        "tws_history_dropped_batches_total {history_dropped}\n"
    ));

    out.push_str("# HELP tws_feed_enabled Whether autonomous Tracker Feed Engine is enabled.\n");
    out.push_str("# TYPE tws_feed_enabled gauge\n");
    out.push_str(&format!(
        "tws_feed_enabled {}\n",
        if feed.enabled { 1 } else { 0 }
    ));

    out.push_str("# HELP tws_feed_runs_total Total autonomous feed polling runs completed.\n");
    out.push_str("# TYPE tws_feed_runs_total counter\n");
    out.push_str(&format!("tws_feed_runs_total {}\n", feed.runs_total));

    out.push_str(
        "# HELP tws_feed_last_fetched_releases Releases fetched during the last feed run.\n",
    );
    out.push_str("# TYPE tws_feed_last_fetched_releases gauge\n");
    out.push_str(&format!(
        "tws_feed_last_fetched_releases {}\n",
        feed.last_fetched_releases
    ));

    out.push_str("# HELP tws_autotest_enabled Whether background tracker auto-test is enabled.\n");
    out.push_str("# TYPE tws_autotest_enabled gauge\n");
    out.push_str(&format!(
        "tws_autotest_enabled {}\n",
        if autotest.config.enabled { 1 } else { 0 }
    ));

    out.push_str("# HELP tws_autotest_runs_total Total tracker auto-test runs completed.\n");
    out.push_str("# TYPE tws_autotest_runs_total counter\n");
    out.push_str(&format!(
        "tws_autotest_runs_total {}\n",
        autotest.runs_total
    ));

    out.push_str("# HELP tws_autotest_last_passed Trackers that passed the last auto-test run.\n");
    out.push_str("# TYPE tws_autotest_last_passed gauge\n");
    out.push_str(&format!(
        "tws_autotest_last_passed {}\n",
        autotest.last_passed
    ));

    out.push_str("# HELP tws_autotest_last_failed Trackers that failed the last auto-test run.\n");
    out.push_str("# TYPE tws_autotest_last_failed gauge\n");
    out.push_str(&format!(
        "tws_autotest_last_failed {}\n",
        autotest.last_failed
    ));

    out.push_str(
        "# HELP tws_webhook_outbox_pending Pending webhook deliveries in SQLite outbox.\n",
    );
    out.push_str("# TYPE tws_webhook_outbox_pending gauge\n");
    out.push_str(&format!("tws_webhook_outbox_pending {}\n", outbox.pending));

    out.push_str(
        "# HELP tws_webhook_outbox_delivered_total Delivered webhook jobs in SQLite outbox.\n",
    );
    out.push_str("# TYPE tws_webhook_outbox_delivered_total counter\n");
    out.push_str(&format!(
        "tws_webhook_outbox_delivered_total {}\n",
        outbox.delivered
    ));

    out.push_str("# HELP tws_webhook_outbox_dead_letter Dead-letter webhook deliveries awaiting manual retry.\n");
    out.push_str("# TYPE tws_webhook_outbox_dead_letter gauge\n");
    out.push_str(&format!(
        "tws_webhook_outbox_dead_letter {}\n",
        outbox.dead_letter
    ));

    if let Some(rss) = read_process_rss_bytes() {
        out.push_str("# HELP tws_process_resident_memory_bytes Resident memory size in bytes.\n");
        out.push_str("# TYPE tws_process_resident_memory_bytes gauge\n");
        out.push_str(&format!("tws_process_resident_memory_bytes {rss}\n"));
    }

    out.push_str("# HELP tws_tracker_enabled Whether tracker is enabled (1) or disabled (0).\n");
    out.push_str("# TYPE tws_tracker_enabled gauge\n");
    out.push_str("# HELP tws_tracker_requests_total Total search requests to tracker.\n");
    out.push_str("# TYPE tws_tracker_requests_total counter\n");
    out.push_str("# HELP tws_tracker_failures_total Total failed search requests to tracker.\n");
    out.push_str("# TYPE tws_tracker_failures_total counter\n");
    out.push_str("# HELP tws_tracker_avg_latency_ms Average tracker search latency in ms.\n");
    out.push_str("# TYPE tws_tracker_avg_latency_ms gauge\n");
    out.push_str("# HELP tws_tracker_healthy 1 if tracker status is ok, 0 otherwise.\n");
    out.push_str("# TYPE tws_tracker_healthy gauge\n");

    for t in trackers {
        let h = state.engine.health_for(&t).await;
        let slug = escape_label(&t.slug);
        let en = if t.enabled { 1 } else { 0 };
        let healthy = if h.status == "ok" { 1 } else { 0 };
        let avg_ms = h.avg_latency_ms.or(h.last_latency_ms).unwrap_or(0);
        out.push_str(&format!("tws_tracker_enabled{{slug=\"{slug}\"}} {en}\n"));
        out.push_str(&format!(
            "tws_tracker_requests_total{{slug=\"{slug}\"}} {}\n",
            h.total_requests
        ));
        out.push_str(&format!(
            "tws_tracker_failures_total{{slug=\"{slug}\"}} {}\n",
            h.total_failures
        ));
        out.push_str(&format!(
            "tws_tracker_avg_latency_ms{{slug=\"{slug}\"}} {avg_ms}\n"
        ));
        out.push_str(&format!(
            "tws_tracker_healthy{{slug=\"{slug}\",status=\"{}\"}} {healthy}\n",
            escape_label(&h.status)
        ));
    }

    let mut resp_headers = HeaderMap::new();
    resp_headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/plain; version=0.0.4; charset=utf-8"),
    );
    (StatusCode::OK, resp_headers, out).into_response()
}

fn escape_label(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Читает RSS процесса из `/proc/self/statm` на Linux (в Docker-контейнере).
fn read_process_rss_bytes() -> Option<u64> {
    let raw = std::fs::read_to_string("/proc/self/statm").ok()?;
    let rss_pages: u64 = raw.split_whitespace().nth(1)?.parse().ok()?;
    Some(rss_pages * 4096)
}
