use std::path::Path;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::models::TrackerRelease;
use crate::parser::parse_release_metadata;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseEvent {
    pub cursor: i64,
    pub event_type: String, // "release.created" | "release.updated" | "release.episodes_added" | "release.infohash_changed" | "release.removed"
    pub release_id: String,
    pub indexer: String,
    pub indexer_id: u32,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub info_hash: Option<String>,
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

/// Вычисляет стабильный детерминированный идентификатор релиза:
/// - `btih:<info_hash>` если есть `info_hash` (сквозная дедупликация между трекерами);
/// - `tws:<16-hex>` от `indexer_id|guid` иначе.
pub fn compute_stable_release_id(rel: &TrackerRelease) -> String {
    if let Some(ref hash) = rel.info_hash {
        let clean = hash.trim().to_ascii_lowercase();
        if clean.len() == 40 {
            return format!("btih:{clean}");
        }
    }
    let mut hasher = Sha256::new();
    hasher.update(rel.indexer_id.to_string().as_bytes());
    hasher.update(b"|");
    hasher.update(rel.guid.as_bytes());
    let digest = hex::encode(hasher.finalize());
    format!("tws:{}", &digest[..16])
}

/// Встроенное хранилище истории релизов и ленты событий на SQLite (WAL).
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
                 indexer_id INTEGER NOT NULL,
                 indexer TEXT NOT NULL,
                 guid TEXT NOT NULL,
                 info_url TEXT,
                 magnet_url TEXT,
                 info_hash TEXT,
                 title TEXT NOT NULL,
                 episodes_label TEXT,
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
                 indexer_id INTEGER NOT NULL,
                 indexer TEXT NOT NULL,
                 title TEXT NOT NULL,
                 guid TEXT,
                 info_hash TEXT,
                 magnet_url TEXT,
                 size INTEGER,
                 seeders INTEGER,
                 episodes_label TEXT,
                 created_at TEXT NOT NULL
             );

             CREATE INDEX IF NOT EXISTS idx_release_events_release
                 ON release_events(release_id);",
        )?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    /// Фиксирует пачку найденных раздач и возвращает сгенерированные события изменений
    /// (`release.created`, `release.updated`, `release.episodes_added`, `release.infohash_changed`).
    pub fn ingest_releases(&self, releases: &[TrackerRelease]) -> anyhow::Result<Vec<ReleaseEvent>> {
        if releases.is_empty() {
            return Ok(Vec::new());
        }
        let now = Utc::now().to_rfc3339();
        let mut conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let tx = conn.transaction()?;
        let mut emitted = Vec::new();

        for rel in releases {
            let release_id = compute_stable_release_id(rel);
            let meta = parse_release_metadata(&rel.title);
            let ep_label = meta.episodes.as_ref().map(|ep| match (ep.to, ep.total) {
                (Some(to), Some(tot)) => format!("{}-{to}/{tot}", ep.from),
                (Some(to), None) => format!("{}-{to}", ep.from),
                (None, Some(tot)) => format!("{}/{tot}", ep.from),
                (None, None) => format!("{}", ep.from),
            });

            let existing: Option<(String, Option<String>, Option<String>, i64)> = tx
                .query_row(
                    "SELECT title, info_hash, episodes_label, size FROM releases WHERE release_id = ?1",
                    params![release_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()?;

            let size_i64 = rel.size.unwrap_or(0) as i64;
            let seeders_i64 = rel.seeders.unwrap_or(0) as i64;
            let leechers_i64 = rel.leechers.unwrap_or(0) as i64;

            match existing {
                None => {
                    tx.execute(
                        "INSERT INTO releases
                         (release_id, indexer_id, indexer, guid, info_url, magnet_url, info_hash, title, episodes_label, size, seeders, leechers, first_seen_at, last_seen_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?13)",
                        params![
                            release_id,
                            rel.indexer_id as i64,
                            rel.indexer,
                            rel.guid,
                            rel.info_url,
                            rel.magnet_url,
                            rel.info_hash,
                            rel.title,
                            ep_label,
                            size_i64,
                            seeders_i64,
                            leechers_i64,
                            now,
                        ],
                    )?;
                    let ev = insert_event(
                        &tx,
                        "release.created",
                        &release_id,
                        rel,
                        ep_label.as_deref(),
                        &now,
                    )?;
                    emitted.push(ev);
                }
                Some((prev_title, prev_hash, prev_ep, prev_size)) => {
                    let event_type = if prev_hash.is_some()
                        && rel.info_hash.is_some()
                        && prev_hash != rel.info_hash
                    {
                        Some("release.infohash_changed")
                    } else if ep_label.is_some() && prev_ep != ep_label {
                        Some("release.episodes_added")
                    } else if prev_title != rel.title || (size_i64 > 0 && prev_size != size_i64) {
                        Some("release.updated")
                    } else {
                        None
                    };

                    tx.execute(
                        "UPDATE releases
                         SET title = ?2, info_hash = COALESCE(?3, info_hash),
                             magnet_url = COALESCE(?4, magnet_url),
                             episodes_label = COALESCE(?5, episodes_label),
                             size = CASE WHEN ?6 > 0 THEN ?6 ELSE size END,
                             seeders = ?7, leechers = ?8, last_seen_at = ?9
                         WHERE release_id = ?1",
                        params![
                            release_id,
                            rel.title,
                            rel.info_hash,
                            rel.magnet_url,
                            ep_label,
                            size_i64,
                            seeders_i64,
                            leechers_i64,
                            now,
                        ],
                    )?;

                    if let Some(ev_type) = event_type {
                        let ev = insert_event(&tx, ev_type, &release_id, rel, ep_label.as_deref(), &now)?;
                        emitted.push(ev);
                    }
                }
            }
        }

        // Храним компактное окно событий (до 20 000 последних), чтобы БД не разрасталась бесконечно
        tx.execute(
            "DELETE FROM release_events WHERE id <= (SELECT MAX(id) - 20000 FROM release_events)",
            [],
        )?;

        tx.commit()?;
        Ok(emitted)
    }

    pub fn changes_since(&self, cursor: i64, limit: usize) -> anyhow::Result<(Vec<ReleaseEvent>, i64)> {
        let lim = limit.clamp(1, 500) as i64;
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn.prepare(
            "SELECT id, event_type, release_id, indexer, indexer_id, title, guid, info_hash, magnet_url, size, seeders, episodes_label, created_at
             FROM release_events
             WHERE id > ?1
             ORDER BY id ASC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![cursor, lim], |r| {
            Ok(ReleaseEvent {
                cursor: r.get(0)?,
                event_type: r.get(1)?,
                release_id: r.get(2)?,
                indexer: r.get(3)?,
                indexer_id: r.get::<_, i64>(4)? as u32,
                title: r.get(5)?,
                guid: r.get(6)?,
                info_hash: r.get(7)?,
                magnet_url: r.get(8)?,
                size: r.get::<_, Option<i64>>(9)?.map(|v| v.max(0) as u64),
                seeders: r.get::<_, Option<i64>>(10)?.map(|v| v.max(0) as u32),
                episodes_label: r.get(11)?,
                created_at: r.get(12)?,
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
            "SELECT release_id, indexer, indexer_id, title, guid, info_url, magnet_url, info_hash, size, seeders, leechers, first_seen_at, last_seen_at
             FROM releases
             ORDER BY last_seen_at DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![lim], |r| {
            Ok(RecentReleaseRecord {
                release_id: r.get(0)?,
                indexer: r.get(1)?,
                indexer_id: r.get::<_, i64>(2)? as u32,
                title: r.get(3)?,
                guid: r.get(4)?,
                info_url: r.get(5)?,
                magnet_url: r.get(6)?,
                info_hash: r.get(7)?,
                size: r.get::<_, i64>(8)?.max(0) as u64,
                seeders: r.get::<_, i64>(9)?.max(0) as u32,
                leechers: r.get::<_, i64>(10)?.max(0) as u32,
                first_seen_at: r.get(11)?,
                last_seen_at: r.get(12)?,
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
            .query_row("SELECT COUNT(*) FROM release_events", [], |r| r.get::<_, i64>(0))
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

    /// Неблокирующий вызов `changes_since` через `tokio::task::spawn_blocking`.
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

    /// Неблокирующий вызов `recent_releases` через `tokio::task::spawn_blocking`.
    pub async fn recent_releases_async(
        self: &Arc<Self>,
        limit: usize,
    ) -> anyhow::Result<Vec<RecentReleaseRecord>> {
        let store = Arc::clone(self);
        tokio::task::spawn_blocking(move || store.recent_releases(limit))
            .await
            .map_err(|e| anyhow::anyhow!("History worker join error: {e}"))?
    }

    /// Неблокирующий вызов `stats` через `tokio::task::spawn_blocking`.
    pub async fn stats_async(self: &Arc<Self>) -> HistoryStats {
        let store = Arc::clone(self);
        tokio::task::spawn_blocking(move || store.stats())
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

fn insert_event(
    tx: &rusqlite::Transaction<'_>,
    event_type: &str,
    release_id: &str,
    rel: &TrackerRelease,
    episodes_label: Option<&str>,
    now: &str,
) -> rusqlite::Result<ReleaseEvent> {
    tx.execute(
        "INSERT INTO release_events
         (event_type, release_id, indexer_id, indexer, title, guid, info_hash, magnet_url, size, seeders, episodes_label, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            event_type,
            release_id,
            rel.indexer_id as i64,
            rel.indexer,
            rel.title,
            rel.guid,
            rel.info_hash,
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
        release_id: release_id.to_string(),
        indexer: rel.indexer.clone(),
        indexer_id: rel.indexer_id,
        title: rel.title.clone(),
        guid: Some(rel.guid.clone()),
        info_hash: rel.info_hash.clone(),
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
    fn tracks_created_and_episodes_added_events_with_cursor() {
        let dir = std::env::temp_dir().join(format!("tws_history_test_{}", uuid::Uuid::new_v4()));
        let store = ReleaseHistoryStore::open(&dir).unwrap();

        let r1 = sample_rel("Harry Potter S01E01-02 of 08 (2026) WEB-DL 1080p", None);
        assert_eq!(store.ingest_releases(&[r1]).unwrap().len(), 1);

        let (evs1, cur1) = store.changes_since(0, 50).unwrap();
        assert_eq!(evs1.len(), 1);
        assert_eq!(evs1[0].event_type, "release.created");
        assert_eq!(evs1[0].episodes_label.as_deref(), Some("1-2/8"));

        // Новая серия вышла в той же раздаче
        let r2 = sample_rel("Harry Potter S01E01-03 of 08 (2026) WEB-DL 1080p", None);
        assert_eq!(store.ingest_releases(&[r2]).unwrap().len(), 1);

        let (evs2, cur2) = store.changes_since(cur1, 50).unwrap();
        assert_eq!(evs2.len(), 1);
        assert_eq!(evs2[0].event_type, "release.episodes_added");
        assert_eq!(evs2[0].episodes_label.as_deref(), Some("1-3/8"));
        assert!(cur2 > cur1);

        // Повтор без изменений не создаёт шумных событий
        let r3 = sample_rel("Harry Potter S01E01-03 of 08 (2026) WEB-DL 1080p", None);
        assert_eq!(store.ingest_releases(&[r3]).unwrap().len(), 0);

        let recent = store.recent_releases(10).unwrap();
        assert_eq!(recent.len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
