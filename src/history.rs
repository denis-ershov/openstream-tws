use std::path::Path;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::Url;

use crate::models::{TrackerRelease, WebhookRecord};
use crate::parser::{ReleaseMetadata, parse_release_metadata};
use crate::webhooks::webhook_matches_event;

/// Структурированное представление набора серий/сезона для точного детектирования новых эпизодов.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpisodeSet {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub season: Option<u32>,
    pub from: u32,
    pub to: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<u32>,
}

impl EpisodeSet {
    pub fn from_metadata(meta: &ReleaseMetadata) -> Option<Self> {
        let ep = meta.episodes.as_ref()?;
        let from = ep.from;
        let to = ep.to.unwrap_or(ep.from).max(from);
        Some(Self {
            season: meta.season,
            from,
            to,
            total: ep.total,
        })
    }

    /// Проверяет, появились ли реально новые серии относительно `prev`:
    /// - `S01E01-12` → `S02E01-02` (новый сезон) → `true`
    /// - `1-8` → `1-9` (рост верхней границы) → `true`
    /// - `5-8` → `1-8` (расширение диапазона вниз, максимум не менялся) → `true`
    /// - `1-8` → `2-9` (добавлена новая серия 9) → `true`
    /// - `1-9` → `1-7` или `1-8` → `2-8` (уменьшение набора серий) → `false`
    pub fn has_new_episodes_compared_to(&self, prev: &Self) -> bool {
        match (prev.season, self.season) {
            (Some(ps), Some(ns)) if ns > ps => true,
            (Some(ps), Some(ns)) if ns < ps => false,
            _ => self.to > prev.to || self.from < prev.from,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseEvent {
    pub cursor: i64,
    pub event_type: String, // "release.created" | "release.updated" | "release.episodes_added" | "release.infohash_changed" | "release.removed"
    /// Стабильный идентификатор публикации на трекере (= `listing_id`, сохранён для обратной совместимости).
    pub release_id: String,
    pub listing_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_id: Option<String>,
    pub revision: u32,
    pub indexer: String,
    pub indexer_id: u32,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub info_hash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_info_hash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub magnet_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seeders: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub episodes_label: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentReleaseRecord {
    pub release_id: String,
    pub listing_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_id: Option<String>,
    pub revision: u32,
    pub indexer: String,
    pub indexer_id: u32,
    pub title: String,
    pub guid: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub info_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub magnet_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub info_hash: Option<String>,
    pub size: u64,
    pub seeders: u32,
    pub leechers: u32,
    pub first_seen_at: String,
    pub last_seen_at: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryStats {
    pub tracked_releases: u64,
    pub total_events: u64,
    pub latest_cursor: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedCheckpoint {
    pub tracker_id: u32,
    pub slug: String,
    pub last_run_at: Option<String>,
    pub last_ok_at: Option<String>,
    pub last_top_guid: Option<String>,
    pub last_fetched: usize,
    pub last_error: Option<String>,
    #[serde(default)]
    pub pages_scanned: u32,
    #[serde(default)]
    pub gap_detected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebhookDeliveryRecord {
    pub id: i64,
    pub webhook_id: String,
    pub event_cursor: i64,
    pub event_type: String,
    pub payload_json: String,
    pub status: String, // "pending" | "delivered" | "dead_letter"
    pub attempts: u32,
    pub max_attempts: u32,
    pub next_retry_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_status_code: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebhookOutboxStats {
    pub pending: u64,
    pub delivered: u64,
    pub dead_letter: u64,
}

/// Нормализует GUID публикации так, чтобы смена зеркала трекера (`rutor.info` → `rutor.is`)
/// не меняла `listing_id` одной и той же темы и не ломала сравнение `last_top_guid`.
pub fn normalize_listing_guid(guid: &str) -> String {
    let trimmed = guid.trim();
    if let Ok(parsed) = Url::parse(trimmed) {
        let mut out = parsed.path().trim_end_matches('/').to_string();
        if let Some(q) = parsed.query().filter(|q| !q.is_empty()) {
            out.push('?');
            out.push_str(q);
        }
        if !out.is_empty() {
            return out;
        }
    }
    trimmed.to_string()
}

/// Постоянный идентификатор публикации на трекере (`listing_id`):
/// зависит ТОЛЬКО от `(indexer_id, normalized_guid)` и НЕ меняется при обновлении `info_hash`.
pub fn compute_listing_id(rel: &TrackerRelease) -> String {
    let mut hasher = Sha256::new();
    hasher.update(rel.indexer_id.to_string().as_bytes());
    hasher.update(b"|");
    hasher.update(normalize_listing_guid(&rel.guid).as_bytes());
    let digest = hex::encode(hasher.finalize());
    format!("tws:{}", &digest[..16])
}

/// Идентификатор содержимого раздачи (`content_id`) по `info_hash` для сквозной дедупликации.
pub fn compute_content_id(rel: &TrackerRelease) -> Option<String> {
    let hash = rel.info_hash.as_deref()?.trim().to_ascii_lowercase();
    if hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(format!("btih:{hash}"))
    } else {
        None
    }
}

/// Обратная совместимость имени функции: возвращает постоянный `listing_id`.
pub fn compute_stable_release_id(rel: &TrackerRelease) -> String {
    compute_listing_id(rel)
}

fn ensure_column(
    conn: &Connection,
    table: &str,
    column: &str,
    col_def: &str,
) -> anyhow::Result<()> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let existing: Vec<String> = stmt
        .query_map([], |r| r.get::<_, String>(1))?
        .filter_map(Result::ok)
        .collect();
    if !existing.iter().any(|c| c.eq_ignore_ascii_case(column)) {
        conn.execute(
            &format!("ALTER TABLE {table} ADD COLUMN {column} {col_def}"),
            [],
        )?;
    }
    Ok(())
}

/// Встроенное хранилище истории релизов, чекпоинтов Feed Engine и Transactional Outbox Webhooks на SQLite (WAL).
pub struct ReleaseHistoryStore {
    conn: Mutex<Connection>,
}

impl ReleaseHistoryStore {
    pub fn open(data_dir: &Path) -> anyhow::Result<Self> {
        std::fs::create_dir_all(data_dir)?;
        let db_path = data_dir.join("history.db");
        let conn = Connection::open(&db_path)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA temp_store = MEMORY;
             PRAGMA busy_timeout = 3000;

             CREATE TABLE IF NOT EXISTS releases (
                 release_id TEXT PRIMARY KEY,
                 content_id TEXT,
                 revision INTEGER NOT NULL DEFAULT 1,
                 indexer_id INTEGER NOT NULL,
                 indexer TEXT NOT NULL,
                 guid TEXT NOT NULL,
                 info_url TEXT,
                 magnet_url TEXT,
                 info_hash TEXT,
                 title TEXT NOT NULL,
                 episodes_label TEXT,
                 episodes_max INTEGER,
                 episodes_json TEXT,
                 size INTEGER NOT NULL DEFAULT 0,
                 seeders INTEGER NOT NULL DEFAULT 0,
                 leechers INTEGER NOT NULL DEFAULT 0,
                 first_seen_at TEXT NOT NULL,
                 last_seen_at TEXT NOT NULL
             );

             CREATE INDEX IF NOT EXISTS idx_releases_last_seen
                 ON releases(last_seen_at DESC);

             CREATE TABLE IF NOT EXISTS release_events (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 event_type TEXT NOT NULL,
                 release_id TEXT NOT NULL,
                 content_id TEXT,
                 revision INTEGER NOT NULL DEFAULT 1,
                 indexer_id INTEGER NOT NULL,
                 indexer TEXT NOT NULL,
                 title TEXT NOT NULL,
                 guid TEXT,
                 info_hash TEXT,
                 previous_info_hash TEXT,
                 magnet_url TEXT,
                 size INTEGER,
                 seeders INTEGER,
                 episodes_label TEXT,
                 created_at TEXT NOT NULL
             );

             CREATE INDEX IF NOT EXISTS idx_release_events_release
                 ON release_events(release_id);

             CREATE TABLE IF NOT EXISTS feed_checkpoints (
                 tracker_id INTEGER PRIMARY KEY,
                 slug TEXT NOT NULL,
                 last_run_at TEXT,
                 last_ok_at TEXT,
                 last_top_guid TEXT,
                 last_fetched INTEGER NOT NULL DEFAULT 0,
                 last_error TEXT,
                 pages_scanned INTEGER NOT NULL DEFAULT 1,
                 gap_detected INTEGER NOT NULL DEFAULT 0
             );

             CREATE TABLE IF NOT EXISTS webhook_deliveries (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 webhook_id TEXT NOT NULL,
                 event_cursor INTEGER NOT NULL,
                 event_type TEXT NOT NULL,
                 payload_json TEXT NOT NULL,
                 status TEXT NOT NULL DEFAULT 'pending',
                 attempts INTEGER NOT NULL DEFAULT 0,
                 max_attempts INTEGER NOT NULL DEFAULT 5,
                 next_retry_at TEXT NOT NULL,
                 last_status_code INTEGER,
                 last_error TEXT,
                 created_at TEXT NOT NULL,
                 updated_at TEXT NOT NULL
             );

             CREATE INDEX IF NOT EXISTS idx_webhook_deliveries_due
                 ON webhook_deliveries(status, next_retry_at);",
        )?;

        // Идемпотентная миграция БД с v0.3/v1.0.0/v1.1.0 на v1.1.1 без потери данных
        ensure_column(&conn, "releases", "content_id", "TEXT")?;
        ensure_column(&conn, "releases", "revision", "INTEGER NOT NULL DEFAULT 1")?;
        ensure_column(&conn, "releases", "episodes_max", "INTEGER")?;
        ensure_column(&conn, "releases", "episodes_json", "TEXT")?;
        ensure_column(&conn, "release_events", "content_id", "TEXT")?;
        ensure_column(
            &conn,
            "release_events",
            "revision",
            "INTEGER NOT NULL DEFAULT 1",
        )?;
        ensure_column(&conn, "release_events", "previous_info_hash", "TEXT")?;
        ensure_column(
            &conn,
            "feed_checkpoints",
            "pages_scanned",
            "INTEGER NOT NULL DEFAULT 1",
        )?;
        ensure_column(
            &conn,
            "feed_checkpoints",
            "gap_detected",
            "INTEGER NOT NULL DEFAULT 0",
        )?;

        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_releases_content_id ON releases(content_id)",
            [],
        )?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_releases_indexer_guid ON releases(indexer_id, guid)",
            [],
        )?;
        // Бэкфилл content_id для старых записей v1.0.0 (`release_id LIKE 'btih:%'`)
        conn.execute(
            "UPDATE releases SET content_id = release_id WHERE content_id IS NULL AND release_id LIKE 'btih:%'",
            [],
        )?;

        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    /// Фиксирует пачку найденных раздач (без постановки webhook-задач; удобно для тестов).
    pub fn ingest_releases(
        &self,
        releases: &[TrackerRelease],
    ) -> anyhow::Result<Vec<ReleaseEvent>> {
        self.ingest_releases_with_webhooks(releases, &[])
    }

    /// Transactional Outbox: в ОДНОЙ SQLite-транзакции обновляет `releases`, пишет `release_events`
    /// и ставит персистентные задачи в `webhook_deliveries`.
    pub fn ingest_releases_with_webhooks(
        &self,
        releases: &[TrackerRelease],
        active_webhooks: &[WebhookRecord],
    ) -> anyhow::Result<Vec<ReleaseEvent>> {
        if releases.is_empty() {
            return Ok(Vec::new());
        }
        let now = Utc::now().to_rfc3339();
        let mut conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let tx = conn.transaction()?;
        let emitted = ingest_releases_in_tx(&tx, releases, active_webhooks, &now)?;
        tx.commit()?;
        Ok(emitted)
    }

    /// Атомарная транзакция для автономного Feed Engine (Zero-Drop ACK):
    /// в ОДНОЙ SQLite-транзакции фиксирует `releases`, `release_events`, `webhook_deliveries`
    /// и `feed_checkpoints`. Checkpoint обновляется ТОЛЬКО после успешного commit.
    pub fn ingest_feed_batch_atomic(
        &self,
        releases: &[TrackerRelease],
        active_webhooks: &[WebhookRecord],
        checkpoint: &FeedCheckpoint,
    ) -> anyhow::Result<Vec<ReleaseEvent>> {
        let now = Utc::now().to_rfc3339();
        let mut conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let tx = conn.transaction()?;
        let emitted = if releases.is_empty() {
            Vec::new()
        } else {
            ingest_releases_in_tx(&tx, releases, active_webhooks, &now)?
        };
        save_feed_checkpoint_in_tx(&tx, checkpoint)?;
        tx.commit()?;
        Ok(emitted)
    }

    pub async fn ingest_feed_batch_atomic_async(
        self: &Arc<Self>,
        releases: Vec<TrackerRelease>,
        active_webhooks: Vec<WebhookRecord>,
        checkpoint: FeedCheckpoint,
    ) -> anyhow::Result<Vec<ReleaseEvent>> {
        let store = Arc::clone(self);
        tokio::task::spawn_blocking(move || {
            store.ingest_feed_batch_atomic(&releases, &active_webhooks, &checkpoint)
        })
        .await
        .map_err(|e| anyhow::anyhow!("Feed atomic commit join error: {e}"))?
    }

    pub fn changes_since(
        &self,
        cursor: i64,
        limit: usize,
    ) -> anyhow::Result<(Vec<ReleaseEvent>, i64)> {
        let lim = limit.clamp(1, 500) as i64;
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn.prepare(
            "SELECT id, event_type, release_id, content_id, revision, indexer, indexer_id, title, guid, info_hash, previous_info_hash, magnet_url, size, seeders, episodes_label, created_at
             FROM release_events
             WHERE id > ?1
             ORDER BY id ASC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![cursor, lim], |r| {
            let release_id: String = r.get(2)?;
            Ok(ReleaseEvent {
                cursor: r.get(0)?,
                event_type: r.get(1)?,
                listing_id: release_id.clone(),
                release_id,
                content_id: r.get(3)?,
                revision: r.get::<_, Option<i64>>(4)?.unwrap_or(1).max(1) as u32,
                indexer: r.get(5)?,
                indexer_id: r.get::<_, i64>(6)? as u32,
                title: r.get(7)?,
                guid: r.get(8)?,
                info_hash: r.get(9)?,
                previous_info_hash: r.get(10)?,
                magnet_url: r.get(11)?,
                size: r.get::<_, Option<i64>>(12)?.map(|v| v.max(0) as u64),
                seeders: r.get::<_, Option<i64>>(13)?.map(|v| v.max(0) as u32),
                episodes_label: r.get(14)?,
                created_at: r.get(15)?,
            })
        })?;
        let mut events = Vec::new();
        for row in rows {
            events.push(row?);
        }
        let next_cursor = events.last().map(|e| e.cursor).unwrap_or(cursor);
        Ok((events, next_cursor))
    }

    pub fn recent_releases(&self, limit: usize) -> anyhow::Result<Vec<RecentReleaseRecord>> {
        let lim = limit.clamp(1, 200) as i64;
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn.prepare(
            "SELECT release_id, content_id, revision, indexer, indexer_id, title, guid, info_url, magnet_url, info_hash, size, seeders, leechers, first_seen_at, last_seen_at
             FROM releases
             ORDER BY last_seen_at DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![lim], |r| {
            let release_id: String = r.get(0)?;
            Ok(RecentReleaseRecord {
                listing_id: release_id.clone(),
                release_id,
                content_id: r.get(1)?,
                revision: r.get::<_, Option<i64>>(2)?.unwrap_or(1).max(1) as u32,
                indexer: r.get(3)?,
                indexer_id: r.get::<_, i64>(4)? as u32,
                title: r.get(5)?,
                guid: r.get(6)?,
                info_url: r.get(7)?,
                magnet_url: r.get(8)?,
                info_hash: r.get(9)?,
                size: r.get::<_, i64>(10)?.max(0) as u64,
                seeders: r.get::<_, i64>(11)?.max(0) as u32,
                leechers: r.get::<_, i64>(12)?.max(0) as u32,
                first_seen_at: r.get(13)?,
                last_seen_at: r.get(14)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn stats(&self) -> HistoryStats {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let tracked_releases: u64 = conn
            .query_row("SELECT COUNT(*) FROM releases", [], |r| r.get::<_, i64>(0))
            .unwrap_or(0)
            .max(0) as u64;
        let total_events: u64 = conn
            .query_row("SELECT COUNT(*) FROM release_events", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap_or(0)
            .max(0) as u64;
        let latest_cursor: i64 = conn
            .query_row("SELECT COALESCE(MAX(id), 0) FROM release_events", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap_or(0);
        HistoryStats {
            tracked_releases,
            total_events,
            latest_cursor,
        }
    }

    // ---- Feed Checkpoints ----

    pub fn save_feed_checkpoint(&self, cp: &FeedCheckpoint) -> anyhow::Result<()> {
        let mut conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let tx = conn.transaction()?;
        save_feed_checkpoint_in_tx(&tx, cp)?;
        tx.commit()?;
        Ok(())
    }

    pub fn list_feed_checkpoints(&self) -> Vec<FeedCheckpoint> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut stmt) = conn.prepare(
            "SELECT tracker_id, slug, last_run_at, last_ok_at, last_top_guid, last_fetched, last_error, pages_scanned, gap_detected
             FROM feed_checkpoints ORDER BY tracker_id ASC",
        ) else {
            return Vec::new();
        };
        stmt.query_map([], |r| {
            Ok(FeedCheckpoint {
                tracker_id: r.get::<_, i64>(0)? as u32,
                slug: r.get(1)?,
                last_run_at: r.get(2)?,
                last_ok_at: r.get(3)?,
                last_top_guid: r.get(4)?,
                last_fetched: r.get::<_, i64>(5)?.max(0) as usize,
                last_error: r.get(6)?,
                pages_scanned: r.get::<_, Option<i64>>(7)?.unwrap_or(1).max(0) as u32,
                gap_detected: r.get::<_, Option<i64>>(8)?.unwrap_or(0) != 0,
            })
        })
        .ok()
        .map(|rows| rows.filter_map(Result::ok).collect())
        .unwrap_or_default()
    }

    // ---- Transactional Webhook Outbox ----

    pub fn due_webhook_deliveries(
        &self,
        limit: usize,
    ) -> anyhow::Result<Vec<WebhookDeliveryRecord>> {
        let now = Utc::now().to_rfc3339();
        let lim = limit.clamp(1, 500) as i64;
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn.prepare(
            "SELECT id, webhook_id, event_cursor, event_type, payload_json, status, attempts, max_attempts, next_retry_at, last_status_code, last_error, created_at, updated_at
             FROM webhook_deliveries
             WHERE status = 'pending' AND next_retry_at <= ?1
             ORDER BY id ASC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![now, lim], map_delivery_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn mark_webhook_delivered(&self, id: i64, status_code: u16) -> anyhow::Result<()> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "UPDATE webhook_deliveries
             SET status = 'delivered', attempts = attempts + 1, last_status_code = ?2, last_error = NULL, updated_at = ?3
             WHERE id = ?1",
            params![id, status_code as i64, now],
        )?;
        Ok(())
    }

    pub fn mark_webhook_failed(
        &self,
        id: i64,
        attempts_next: u32,
        max_attempts: u32,
        status_code: Option<u16>,
        error_msg: &str,
        backoff_secs: i64,
    ) -> anyhow::Result<bool> {
        let now_dt = Utc::now();
        let now = now_dt.to_rfc3339();
        let is_dead = attempts_next >= max_attempts;
        let next_status = if is_dead { "dead_letter" } else { "pending" };
        let next_retry = (now_dt + Duration::seconds(backoff_secs.max(5))).to_rfc3339();
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "UPDATE webhook_deliveries
             SET status = ?2, attempts = ?3, next_retry_at = ?4, last_status_code = ?5, last_error = ?6, updated_at = ?7
             WHERE id = ?1",
            params![
                id,
                next_status,
                attempts_next as i64,
                next_retry,
                status_code.map(|c| c as i64),
                error_msg,
                now,
            ],
        )?;
        Ok(is_dead)
    }

    pub fn list_webhook_deliveries(
        &self,
        limit: usize,
    ) -> anyhow::Result<Vec<WebhookDeliveryRecord>> {
        let lim = limit.clamp(1, 200) as i64;
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn.prepare(
            "SELECT id, webhook_id, event_cursor, event_type, payload_json, status, attempts, max_attempts, next_retry_at, last_status_code, last_error, created_at, updated_at
             FROM webhook_deliveries
             ORDER BY id DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![lim], map_delivery_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn retry_webhook_delivery(&self, id: i64) -> anyhow::Result<bool> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let affected = conn.execute(
            "UPDATE webhook_deliveries
             SET status = 'pending', attempts = 0, next_retry_at = ?2, updated_at = ?2
             WHERE id = ?1",
            params![id, now],
        )?;
        Ok(affected > 0)
    }

    pub fn webhook_outbox_stats(&self) -> WebhookOutboxStats {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let count_for = |st: &str| -> u64 {
            conn.query_row(
                "SELECT COUNT(*) FROM webhook_deliveries WHERE status = ?1",
                params![st],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
            .max(0) as u64
        };
        WebhookOutboxStats {
            pending: count_for("pending"),
            delivered: count_for("delivered"),
            dead_letter: count_for("dead_letter"),
        }
    }

    pub fn prune_webhook_deliveries(
        &self,
        delivered_days: i64,
        dead_days: i64,
    ) -> anyhow::Result<usize> {
        let now = Utc::now();
        let del_cutoff = (now - Duration::days(delivered_days.max(1))).to_rfc3339();
        let dead_cutoff = (now - Duration::days(dead_days.max(1))).to_rfc3339();
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let n1 = conn.execute(
            "DELETE FROM webhook_deliveries WHERE status = 'delivered' AND updated_at < ?1",
            params![del_cutoff],
        )?;
        let n2 = conn.execute(
            "DELETE FROM webhook_deliveries WHERE status = 'dead_letter' AND updated_at < ?1",
            params![dead_cutoff],
        )?;
        Ok(n1 + n2)
    }

    // ---- Async spawn_blocking wrappers ----

    pub async fn changes_since_async(
        self: &Arc<Self>,
        cursor: i64,
        limit: usize,
    ) -> anyhow::Result<(Vec<ReleaseEvent>, i64)> {
        let store = Arc::clone(self);
        tokio::task::spawn_blocking(move || store.changes_since(cursor, limit))
            .await
            .map_err(|e| anyhow::anyhow!("History worker join error: {e}"))?
    }

    pub async fn recent_releases_async(
        self: &Arc<Self>,
        limit: usize,
    ) -> anyhow::Result<Vec<RecentReleaseRecord>> {
        let store = Arc::clone(self);
        tokio::task::spawn_blocking(move || store.recent_releases(limit))
            .await
            .map_err(|e| anyhow::anyhow!("History worker join error: {e}"))?
    }

    pub async fn stats_async(self: &Arc<Self>) -> HistoryStats {
        let store = Arc::clone(self);
        tokio::task::spawn_blocking(move || store.stats())
            .await
            .unwrap_or_default()
    }

    pub async fn list_webhook_deliveries_async(
        self: &Arc<Self>,
        limit: usize,
    ) -> anyhow::Result<Vec<WebhookDeliveryRecord>> {
        let store = Arc::clone(self);
        tokio::task::spawn_blocking(move || store.list_webhook_deliveries(limit))
            .await
            .map_err(|e| anyhow::anyhow!("History worker join error: {e}"))?
    }

    pub async fn retry_webhook_delivery_async(self: &Arc<Self>, id: i64) -> anyhow::Result<bool> {
        let store = Arc::clone(self);
        tokio::task::spawn_blocking(move || store.retry_webhook_delivery(id))
            .await
            .map_err(|e| anyhow::anyhow!("History worker join error: {e}"))?
    }

    pub async fn webhook_outbox_stats_async(self: &Arc<Self>) -> WebhookOutboxStats {
        let store = Arc::clone(self);
        tokio::task::spawn_blocking(move || store.webhook_outbox_stats())
            .await
            .unwrap_or_default()
    }

    pub async fn list_feed_checkpoints_async(self: &Arc<Self>) -> Vec<FeedCheckpoint> {
        let store = Arc::clone(self);
        tokio::task::spawn_blocking(move || store.list_feed_checkpoints())
            .await
            .unwrap_or_default()
    }

    #[allow(dead_code)]
    pub fn prune_older_than(&self, cutoff: DateTime<Utc>) -> anyhow::Result<usize> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let deleted = conn.execute(
            "DELETE FROM releases WHERE last_seen_at < ?1",
            params![cutoff.to_rfc3339()],
        )?;
        Ok(deleted)
    }
}

fn save_feed_checkpoint_in_tx(
    tx: &rusqlite::Transaction<'_>,
    cp: &FeedCheckpoint,
) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO feed_checkpoints
         (tracker_id, slug, last_run_at, last_ok_at, last_top_guid, last_fetched, last_error, pages_scanned, gap_detected)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(tracker_id) DO UPDATE SET
           slug = excluded.slug,
           last_run_at = excluded.last_run_at,
           last_ok_at = COALESCE(excluded.last_ok_at, feed_checkpoints.last_ok_at),
           last_top_guid = COALESCE(excluded.last_top_guid, feed_checkpoints.last_top_guid),
           last_fetched = excluded.last_fetched,
           last_error = excluded.last_error,
           pages_scanned = excluded.pages_scanned,
           gap_detected = excluded.gap_detected",
        params![
            cp.tracker_id as i64,
            cp.slug,
            cp.last_run_at,
            cp.last_ok_at,
            cp.last_top_guid,
            cp.last_fetched as i64,
            cp.last_error,
            cp.pages_scanned as i64,
            if cp.gap_detected { 1_i64 } else { 0_i64 },
        ],
    )?;
    Ok(())
}

fn ingest_releases_in_tx(
    tx: &rusqlite::Transaction<'_>,
    releases: &[TrackerRelease],
    active_webhooks: &[WebhookRecord],
    now: &str,
) -> anyhow::Result<Vec<ReleaseEvent>> {
    let mut emitted = Vec::new();

    for rel in releases {
        let listing_id = compute_listing_id(rel);
        let content_id = compute_content_id(rel);
        let meta = parse_release_metadata(&rel.title);
        let ep_label = meta.episodes.as_ref().map(|ep| match (ep.to, ep.total) {
            (Some(to), Some(tot)) => format!("{}-{to}/{tot}", ep.from),
            (Some(to), None) => format!("{}-{to}", ep.from),
            (None, Some(tot)) => format!("{}/{tot}", ep.from),
            (None, None) => format!("{}", ep.from),
        });
        let ep_set = EpisodeSet::from_metadata(&meta);
        let ep_max: Option<i64> = ep_set.as_ref().map(|s| s.to as i64);
        let ep_json: Option<String> = ep_set.as_ref().and_then(|s| serde_json::to_string(s).ok());

        type ExistingRow = (
            String,
            String,
            Option<String>,
            Option<String>,
            Option<i64>,
            Option<String>,
            i64,
            i64,
        );
        let norm_guid = normalize_listing_guid(&rel.guid);
        let existing: Option<ExistingRow> = tx
            .query_row(
                "SELECT release_id, title, info_hash, episodes_label, episodes_max, episodes_json, size, revision
                 FROM releases WHERE release_id = ?1",
                params![listing_id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                        r.get(7)?,
                    ))
                },
            )
            .optional()?
            .or_else(|| {
                // Фолбэк для старых записей v1.0.0 (`btih:...`), включая случай смены зеркала до миграции
                tx.query_row(
                    "SELECT release_id, title, info_hash, episodes_label, episodes_max, episodes_json, size, revision
                     FROM releases
                     WHERE indexer_id = ?1 AND (guid = ?2 OR guid LIKE '%' || ?3)
                     LIMIT 1",
                    params![rel.indexer_id as i64, rel.guid, norm_guid],
                    |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                            r.get(6)?,
                            r.get(7)?,
                        ))
                    },
                )
                .optional()
                .ok()
                .flatten()
            });

        let size_i64 = rel.size.unwrap_or(0) as i64;
        let seeders_i64 = rel.seeders.unwrap_or(0) as i64;
        let leechers_i64 = rel.leechers.unwrap_or(0) as i64;

        match existing {
            None => {
                tx.execute(
                    "INSERT INTO releases
                     (release_id, content_id, revision, indexer_id, indexer, guid, info_url, magnet_url, info_hash, title, episodes_label, episodes_max, episodes_json, size, seeders, leechers, first_seen_at, last_seen_at)
                     VALUES (?1, ?2, 1, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?16)",
                    params![
                        listing_id,
                        content_id,
                        rel.indexer_id as i64,
                        rel.indexer,
                        rel.guid,
                        rel.info_url,
                        rel.magnet_url,
                        rel.info_hash,
                        rel.title,
                        ep_label,
                        ep_max,
                        ep_json,
                        size_i64,
                        seeders_i64,
                        leechers_i64,
                        now,
                    ],
                )?;
                let ev = insert_event(
                    tx,
                    "release.created",
                    &listing_id,
                    content_id.as_deref(),
                    1,
                    rel,
                    None,
                    ep_label.as_deref(),
                    now,
                )?;
                emitted.push(ev);
            }
            Some((
                prev_pk,
                prev_title,
                prev_hash,
                prev_ep_label,
                prev_ep_max,
                prev_ep_json,
                prev_size,
                prev_rev,
            )) => {
                let hash_changed = match (prev_hash.as_deref(), rel.info_hash.as_deref()) {
                    (Some(p), Some(n)) => !p.eq_ignore_ascii_case(n),
                    _ => false,
                };

                // Структурированное сравнение EpisodeSet (сезон + диапазон from..=to)
                // с fallback на разбор `prev_title` / `prev_ep_max` для старых строк v1.0.0.
                let prev_ep_set: Option<EpisodeSet> = prev_ep_json
                    .as_deref()
                    .and_then(|raw| serde_json::from_str::<EpisodeSet>(raw).ok())
                    .or_else(|| EpisodeSet::from_metadata(&parse_release_metadata(&prev_title)));

                let episodes_increased = match (&prev_ep_set, &ep_set) {
                    (Some(prev_s), Some(new_s)) => new_s.has_new_episodes_compared_to(prev_s),
                    (None, Some(_)) => prev_ep_label.is_none() && prev_ep_max.is_none(),
                    _ => false,
                };

                let meta_changed = prev_title != rel.title
                    || (size_i64 > 0 && prev_size != size_i64)
                    || prev_ep_label != ep_label;

                let any_change = hash_changed || episodes_increased || meta_changed;
                let next_rev = if any_change {
                    (prev_rev.max(1) + 1) as u32
                } else {
                    prev_rev.max(1) as u32
                };

                tx.execute(
                    "UPDATE releases
                     SET release_id = ?2,
                         content_id = COALESCE(?3, content_id),
                         revision = ?4,
                         title = ?5,
                         info_hash = COALESCE(?6, info_hash),
                         magnet_url = COALESCE(?7, magnet_url),
                         episodes_label = COALESCE(?8, episodes_label),
                         episodes_max = COALESCE(?9, episodes_max),
                         episodes_json = COALESCE(?10, episodes_json),
                         size = CASE WHEN ?11 > 0 THEN ?11 ELSE size END,
                         seeders = ?12,
                         leechers = ?13,
                         last_seen_at = ?14
                     WHERE release_id = ?1",
                    params![
                        prev_pk,
                        listing_id,
                        content_id,
                        next_rev as i64,
                        rel.title,
                        rel.info_hash,
                        rel.magnet_url,
                        ep_label,
                        ep_max,
                        ep_json,
                        size_i64,
                        seeders_i64,
                        leechers_i64,
                        now,
                    ],
                )?;

                if episodes_increased {
                    let ev = insert_event(
                        tx,
                        "release.episodes_added",
                        &listing_id,
                        content_id.as_deref(),
                        next_rev,
                        rel,
                        if hash_changed {
                            prev_hash.as_deref()
                        } else {
                            None
                        },
                        ep_label.as_deref(),
                        now,
                    )?;
                    emitted.push(ev);
                }
                if hash_changed {
                    let ev = insert_event(
                        tx,
                        "release.infohash_changed",
                        &listing_id,
                        content_id.as_deref(),
                        next_rev,
                        rel,
                        prev_hash.as_deref(),
                        ep_label.as_deref(),
                        now,
                    )?;
                    emitted.push(ev);
                } else if !episodes_increased && meta_changed {
                    let ev = insert_event(
                        tx,
                        "release.updated",
                        &listing_id,
                        content_id.as_deref(),
                        next_rev,
                        rel,
                        None,
                        ep_label.as_deref(),
                        now,
                    )?;
                    emitted.push(ev);
                }
            }
        }
    }

    // Transactional Outbox: ставим задачи доставки вебхукам в той же транзакции SQLite
    if !emitted.is_empty() && !active_webhooks.is_empty() {
        for hook in active_webhooks.iter().filter(|h| h.enabled) {
            let matched: Vec<&ReleaseEvent> = emitted
                .iter()
                .filter(|ev| webhook_matches_event(hook, ev))
                .collect();
            if matched.is_empty() {
                continue;
            }
            let last_cursor = matched.last().map(|e| e.cursor).unwrap_or(0);
            let primary_type = if matched.len() == 1 {
                matched[0].event_type.clone()
            } else {
                "release.batch".to_string()
            };
            let payload = serde_json::json!({
                "app": "OpenStream TWS",
                "version": env!("CARGO_PKG_VERSION"),
                "webhookId": hook.id,
                "count": matched.len(),
                "events": matched,
            });
            let payload_json = serde_json::to_string(&payload)?;
            tx.execute(
                "INSERT INTO webhook_deliveries
                 (webhook_id, event_cursor, event_type, payload_json, status, attempts, max_attempts, next_retry_at, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, 'pending', 0, 5, ?5, ?5, ?5)",
                params![hook.id, last_cursor, primary_type, payload_json, now],
            )?;
        }
    }

    // Компактное окно событий (до 20 000 последних)
    tx.execute(
        "DELETE FROM release_events WHERE id <= (SELECT MAX(id) - 20000 FROM release_events)",
        [],
    )?;

    Ok(emitted)
}

fn map_delivery_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<WebhookDeliveryRecord> {
    Ok(WebhookDeliveryRecord {
        id: r.get(0)?,
        webhook_id: r.get(1)?,
        event_cursor: r.get(2)?,
        event_type: r.get(3)?,
        payload_json: r.get(4)?,
        status: r.get(5)?,
        attempts: r.get::<_, i64>(6)?.max(0) as u32,
        max_attempts: r.get::<_, i64>(7)?.max(1) as u32,
        next_retry_at: r.get(8)?,
        last_status_code: r.get::<_, Option<i64>>(9)?.map(|v| v as u16),
        last_error: r.get(10)?,
        created_at: r.get(11)?,
        updated_at: r.get(12)?,
    })
}

#[allow(clippy::too_many_arguments)]
fn insert_event(
    tx: &rusqlite::Transaction<'_>,
    event_type: &str,
    listing_id: &str,
    content_id: Option<&str>,
    revision: u32,
    rel: &TrackerRelease,
    previous_info_hash: Option<&str>,
    episodes_label: Option<&str>,
    now: &str,
) -> rusqlite::Result<ReleaseEvent> {
    tx.execute(
        "INSERT INTO release_events
         (event_type, release_id, content_id, revision, indexer_id, indexer, title, guid, info_hash, previous_info_hash, magnet_url, size, seeders, episodes_label, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            event_type,
            listing_id,
            content_id,
            revision as i64,
            rel.indexer_id as i64,
            rel.indexer,
            rel.title,
            rel.guid,
            rel.info_hash,
            previous_info_hash,
            rel.magnet_url,
            rel.size.map(|v| v as i64),
            rel.seeders.map(|v| v as i64),
            episodes_label,
            now,
        ],
    )?;
    let cursor = tx.last_insert_rowid();
    Ok(ReleaseEvent {
        cursor,
        event_type: event_type.to_string(),
        release_id: listing_id.to_string(),
        listing_id: listing_id.to_string(),
        content_id: content_id.map(ToOwned::to_owned),
        revision,
        indexer: rel.indexer.clone(),
        indexer_id: rel.indexer_id,
        title: rel.title.clone(),
        guid: Some(rel.guid.clone()),
        info_hash: rel.info_hash.clone(),
        previous_info_hash: previous_info_hash.map(ToOwned::to_owned),
        magnet_url: rel.magnet_url.clone(),
        size: rel.size,
        seeders: rel.seeders,
        episodes_label: episodes_label.map(ToOwned::to_owned),
        created_at: now.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_rel(title: &str, hash: Option<&str>) -> TrackerRelease {
        TrackerRelease {
            title: title.to_string(),
            guid: "https://rutor.info/torrent/1001".to_string(),
            info_url: Some("https://rutor.info/torrent/1001".to_string()),
            download_target: None,
            magnet_url: hash.map(|h| format!("magnet:?xt=urn:btih:{h}")),
            info_hash: hash.map(ToOwned::to_owned),
            indexer: "RuTor".to_string(),
            indexer_id: 1,
            size: Some(10_000_000_000),
            seeders: Some(120),
            leechers: Some(5),
            publish_date: None,
            categories: vec![5000],
            imdb_id: None,
        }
    }

    #[test]
    fn tracks_episodes_added_and_infohash_changed_on_same_listing_id() {
        let dir = std::env::temp_dir().join(format!("tws_history_test_{}", uuid::Uuid::new_v4()));
        let store = ReleaseHistoryStore::open(&dir).unwrap();

        let h1 = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let h2 = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

        let r1 = sample_rel("Frieren S01E01-08 of 28 (2026) WEB-DL 1080p", Some(h1));
        let evs1 = store.ingest_releases(&[r1]).unwrap();
        assert_eq!(evs1.len(), 1);
        assert_eq!(evs1[0].event_type, "release.created");
        let listing_id = evs1[0].listing_id.clone();

        let mut r2 = sample_rel("Frieren S01E01-09 of 28 (2026) WEB-DL 1080p", Some(h2));
        r2.guid = "https://rutor.is/torrent/1001".to_string();
        let evs2 = store.ingest_releases(&[r2]).unwrap();
        assert_eq!(evs2.len(), 2);
        assert_eq!(evs2[0].event_type, "release.episodes_added");
        assert_eq!(evs2[0].listing_id, listing_id);
        assert_eq!(evs2[1].event_type, "release.infohash_changed");
        assert_eq!(evs2[1].previous_info_hash.as_deref(), Some(h1));

        let r3 = sample_rel("Frieren S01E01-07 of 28 (2026) WEB-DL 1080p", Some(h2));
        let evs3 = store.ingest_releases(&[r3]).unwrap();
        assert_eq!(evs3.len(), 1);
        assert_eq!(evs3[0].event_type, "release.updated");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn episode_set_detects_lower_bound_expansion_and_new_season() {
        let dir = std::env::temp_dir().join(format!("tws_epset_test_{}", uuid::Uuid::new_v4()));
        let store = ReleaseHistoryStore::open(&dir).unwrap();

        // 5-8 -> 1-8 (максимум 8 не изменился, но добавились ранние серии 1-4!)
        let r1 = sample_rel("Anime Show S01E05-08 (2026) 1080p", None);
        assert_eq!(
            store.ingest_releases(&[r1]).unwrap()[0].event_type,
            "release.created"
        );

        let r2 = sample_rel("Anime Show S01E01-08 (2026) 1080p", None);
        assert_eq!(
            store.ingest_releases(&[r2]).unwrap()[0].event_type,
            "release.episodes_added"
        );

        // S01E01-08 -> S02E01-02 (начался новый сезон!)
        let r3 = sample_rel("Anime Show S02E01-02 (2026) 1080p", None);
        assert_eq!(
            store.ingest_releases(&[r3]).unwrap()[0].event_type,
            "release.episodes_added"
        );

        // S02E01-02 -> S02E02-02 (сужение диапазона — не добавление!)
        let r4 = sample_rel("Anime Show S02E02-02 (2026) 1080p", None);
        assert_eq!(
            store.ingest_releases(&[r4]).unwrap()[0].event_type,
            "release.updated"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn transactional_outbox_persists_webhook_deliveries_atomically() {
        let dir = std::env::temp_dir().join(format!("tws_outbox_test_{}", uuid::Uuid::new_v4()));
        let store = ReleaseHistoryStore::open(&dir).unwrap();
        let hook = WebhookRecord {
            id: "wh-1".to_string(),
            name: "AniSync".to_string(),
            url: "https://anisync.ru/webhook".to_string(),
            enabled: true,
            events: vec!["release.created".to_string()],
            query_filter: Some("frieren".to_string()),
            secret_enc: None,
            created_at: Utc::now(),
            last_delivery_at: None,
            last_status: None,
        };

        let r1 = sample_rel("Frieren S01E01-12 1080p", None);
        let evs = store.ingest_releases_with_webhooks(&[r1], &[hook]).unwrap();
        assert_eq!(evs.len(), 1);

        let due = store.due_webhook_deliveries(10).unwrap();
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].webhook_id, "wh-1");
        assert_eq!(due[0].status, "pending");

        let dead = store
            .mark_webhook_failed(due[0].id, 5, 5, Some(502), "HTTP 502", 60)
            .unwrap();
        assert!(dead);
        assert_eq!(store.webhook_outbox_stats().dead_letter, 1);

        assert!(store.retry_webhook_delivery(due[0].id).unwrap());
        assert_eq!(store.webhook_outbox_stats().pending, 1);

        store.mark_webhook_delivered(due[0].id, 200).unwrap();
        assert_eq!(store.webhook_outbox_stats().delivered, 1);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
