use std::collections::HashMap;
use std::convert::Infallible;
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};
use tokio_stream::wrappers::ReceiverStream;
use tokio_stream::StreamExt;

use crate::api::AppState;
use crate::engine::StreamSearchEvent;
use crate::history::{compute_content_id, compute_listing_id};
use crate::models::{SearchRequest, TrackerRelease, TrackerSearchDiagnostic};
use crate::parser::{parse_release_metadata, DynamicRange, ReleaseMetadata};

#[derive(Debug, Clone, Deserialize, Default)]
pub struct TwsFilterParams {
    pub q: Option<String>,
    pub imdb_id: Option<String>,
    /// Список ID или slug трекеров через запятую (например `rutor,nnmclub` или `1,2`)
    pub trackers: Option<String>,
    /// Фильтр качества через запятую (`2160p,1080p,720p,480p`)
    pub quality: Option<String>,
    /// Фильтр HDR через запятую (`dv,hdr10+,hdr10,hdr,sdr`)
    pub hdr: Option<String>,
    /// Фильтр источника через запятую (`web-dl,webrip,bdremux,bdrip`)
    pub source: Option<String>,
    /// Фильтр аудио через запятую (`ru,en,dub,mvo,dvo,avo,original`)
    pub audio: Option<String>,
    /// Фильтр студий через запятую (подстрока, без учёта регистра)
    pub studio: Option<String>,
    /// Только раздачи с субтитрами (`true`/`false`)
    pub subtitles: Option<bool>,
    /// Фильтр по номеру сезона
    pub season: Option<u32>,
    /// Исключить не-видео раздачи (аудиокниги, игры, музыку и т.п.)
    pub only_video: Option<bool>,
    /// Дедупликация одинаковых раздач по `infoHash` (остаётся релиз с макс. сидами)
    pub dedupe: Option<bool>,
    /// Минимальное число сидов
    pub min_seeders: Option<u32>,
    /// Минимальный размер в ГБ
    pub min_size_gb: Option<f64>,
    /// Максимальный размер в ГБ
    pub max_size_gb: Option<f64>,
    /// Сортировка: `seeders` (по умолчанию) | `size` | `size_asc` | `date` | `relevance`
    pub sort: Option<String>,
    pub limit: Option<usize>,
    pub bypass_cache: Option<bool>,
    pub apikey: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TwsReleaseDto {
    pub release_id: String,
    pub listing_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_id: Option<String>,
    pub title: String,
    pub guid: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub info_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub magnet_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub info_hash: Option<String>,
    pub indexer: String,
    pub indexer_id: u32,
    pub size: u64,
    pub seeders: u32,
    pub leechers: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub publish_date: Option<String>,
    pub categories: Vec<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub imdb_id: Option<String>,
    #[serde(skip_serializing_if = "is_one")]
    pub duplicate_count: u32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub alt_indexers: Vec<String>,
    pub metadata: ReleaseMetadata,
}

fn is_one(v: &u32) -> bool {
    *v <= 1
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TwsSearchResponse {
    pub query: String,
    pub total_before_filter: usize,
    pub total: usize,
    pub from_cache: bool,
    pub partial: bool,
    pub latency_ms: u64,
    pub diagnostics: Vec<TrackerSearchDiagnostic>,
    pub releases: Vec<TwsReleaseDto>,
}

#[derive(Debug, Deserialize)]
pub struct ParseQuery {
    pub title: String,
    pub apikey: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ApiKeyOnly {
    pub apikey: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ChangesQuery {
    pub cursor: Option<i64>,
    pub limit: Option<usize>,
    pub apikey: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RecentQuery {
    pub limit: Option<usize>,
    pub apikey: Option<String>,
}

fn split_csv_lower(raw: &Option<String>) -> Vec<String> {
    raw.as_deref()
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Применяет фильтры, опциональную дедупликацию по `infoHash` и сортировку к списку раздач.
pub fn filter_and_enrich(
    releases: Vec<TrackerRelease>,
    params: &TwsFilterParams,
    base_url: &str,
    api_key_for_download: Option<&str>,
) -> Vec<TwsReleaseDto> {
    let qualities = split_csv_lower(&params.quality);
    let hdrs = split_csv_lower(&params.hdr);
    let sources = split_csv_lower(&params.source);
    let audios = split_csv_lower(&params.audio);
    let studios = split_csv_lower(&params.studio);
    let min_bytes = params.min_size_gb.map(|g| (g * 1024.0 * 1024.0 * 1024.0) as u64);
    let max_bytes = params.max_size_gb.map(|g| (g * 1024.0 * 1024.0 * 1024.0) as u64);

    let mut items: Vec<TwsReleaseDto> = releases
        .into_iter()
        .filter_map(|rel| {
            let meta = parse_release_metadata(&rel.title);

            if params.only_video == Some(true) && !meta.is_video {
                return None;
            }
            if let Some(min_s) = params.min_seeders
                && rel.seeders.unwrap_or(0) < min_s {
                    return None;
                }
            if let Some(min_b) = min_bytes
                && rel.size.unwrap_or(0) < min_b {
                    return None;
                }
            if let Some(max_b) = max_bytes {
                let sz = rel.size.unwrap_or(0);
                if sz > 0 && sz > max_b {
                    return None;
                }
            }
            if let Some(req_season) = params.season
                && meta.season != Some(req_season) {
                    return None;
                }
            if let Some(req_subs) = params.subtitles
                && meta.has_subtitles != req_subs {
                    return None;
                }
            if !qualities.is_empty() {
                let res = meta.resolution.as_ref()?;
                if !qualities.iter().any(|q| res.eq_ignore_ascii_case(q)) {
                    return None;
                }
            }
            if !hdrs.is_empty() {
                let matched = hdrs.iter().any(|want| {
                    if want == "sdr" {
                        meta.dynamic_range == DynamicRange::Sdr
                            || (meta.dynamic_range == DynamicRange::Unknown && meta.hdr.is_empty())
                    } else {
                        meta.hdr.iter().any(|h| h.eq_ignore_ascii_case(want))
                    }
                });
                if !matched {
                    return None;
                }
            }
            if !sources.is_empty() {
                let src = meta.source.as_ref()?;
                if !sources.iter().any(|s| src.eq_ignore_ascii_case(s)) {
                    return None;
                }
            }
            if !audios.is_empty() {
                let matched = audios.iter().any(|want| {
                    meta.audio_languages.iter().any(|l| l.eq_ignore_ascii_case(want))
                        || meta.audio_types.iter().any(|t| t.eq_ignore_ascii_case(want))
                        || meta.audio_codecs.iter().any(|c| c.eq_ignore_ascii_case(want))
                });
                if !matched {
                    return None;
                }
            }
            if !studios.is_empty() {
                let matched = studios.iter().any(|want| {
                    meta.studios
                        .iter()
                        .any(|st| st.to_lowercase().contains(want))
                });
                if !matched {
                    return None;
                }
            }

            let listing_id = compute_listing_id(&rel);
            let content_id = compute_content_id(&rel);
            let release_id = listing_id.clone();
            let dl_target = rel.download_target.as_deref().unwrap_or(&rel.guid);
            let download_url = if dl_target.starts_with("magnet:") {
                None
            } else if let Some(key) = api_key_for_download {
                Some(format!(
                    "{}/{}/download?apikey={}&guid={}",
                    base_url,
                    rel.indexer_id,
                    urlencoding::encode(key),
                    urlencoding::encode(dl_target)
                ))
            } else {
                Some(format!(
                    "{}/{}/download?guid={}",
                    base_url,
                    rel.indexer_id,
                    urlencoding::encode(dl_target)
                ))
            };

            Some(TwsReleaseDto {
                release_id,
                listing_id,
                content_id,
                title: rel.title,
                guid: rel.guid,
                info_url: rel.info_url,
                download_url,
                magnet_url: rel.magnet_url,
                info_hash: rel.info_hash,
                indexer: rel.indexer,
                indexer_id: rel.indexer_id,
                size: rel.size.unwrap_or(0),
                seeders: rel.seeders.unwrap_or(0),
                leechers: rel.leechers.unwrap_or(0),
                publish_date: rel.publish_date.map(|d| d.to_rfc3339()),
                categories: rel.categories,
                imdb_id: rel.imdb_id,
                duplicate_count: 1,
                alt_indexers: Vec::new(),
                metadata: meta,
            })
        })
        .collect();

    if params.dedupe == Some(true) {
        items = dedupe_by_info_hash(items);
    }

    match params.sort.as_deref().unwrap_or("seeders") {
        "size" => items.sort_by_key(|b| std::cmp::Reverse(b.size)),
        "size_asc" => items.sort_by_key(|a| a.size),
        "date" => items.sort_by(|a, b| b.publish_date.cmp(&a.publish_date)),
        "relevance" => {}
        _ => items.sort_by(|a, b| b.seeders.cmp(&a.seeders).then_with(|| b.size.cmp(&a.size))),
    }

    let limit = params.limit.unwrap_or(200).clamp(1, 500);
    items.truncate(limit);
    items
}

/// Дедупликация релизов по `infoHash`: сохраняет лучший по сидам экземпляр и отмечает альтернативные трекеры.
fn dedupe_by_info_hash(items: Vec<TwsReleaseDto>) -> Vec<TwsReleaseDto> {
    let mut out: Vec<TwsReleaseDto> = Vec::with_capacity(items.len());
    let mut by_hash: HashMap<String, usize> = HashMap::new();

    for item in items {
        let Some(ref raw_hash) = item.info_hash else {
            out.push(item);
            continue;
        };
        let hash = raw_hash.trim().to_ascii_lowercase();
        if hash.len() != 40 {
            out.push(item);
            continue;
        }
        if let Some(&idx) = by_hash.get(&hash) {
            let existing = &mut out[idx];
            existing.duplicate_count = existing.duplicate_count.saturating_add(1);
            if item.seeders > existing.seeders {
                let prev_indexer = existing.indexer.clone();
                if !existing.alt_indexers.contains(&prev_indexer) {
                    existing.alt_indexers.push(prev_indexer);
                }
                let prev_dupes = existing.duplicate_count;
                let prev_alts = existing.alt_indexers.clone();
                *existing = item;
                existing.duplicate_count = prev_dupes;
                existing.alt_indexers = prev_alts;
            } else if item.indexer != existing.indexer
                && !existing.alt_indexers.contains(&item.indexer)
            {
                existing.alt_indexers.push(item.indexer);
            }
        } else {
            by_hash.insert(hash, out.len());
            out.push(item);
        }
    }
    out
}

pub fn resolve_tracker_tokens(
    trackers: &[crate::models::TrackerConfig],
    raw: &Option<String>,
) -> Result<Option<Vec<u32>>, Vec<String>> {
    let tokens = split_csv_lower(raw);
    if tokens.is_empty() {
        return Ok(None);
    }
    let mut ids = Vec::new();
    let mut unknown = Vec::new();
    for tok in tokens {
        if let Ok(num) = tok.parse::<u32>() {
            if trackers.iter().any(|t| t.id == num) {
                if !ids.contains(&num) {
                    ids.push(num);
                }
            } else {
                unknown.push(tok);
            }
        } else if let Some(found) = trackers.iter().find(|t| t.slug.eq_ignore_ascii_case(&tok)) {
            if !ids.contains(&found.id) {
                ids.push(found.id);
            }
        } else {
            unknown.push(tok);
        }
    }
    if !unknown.is_empty() {
        return Err(unknown);
    }
    Ok(Some(ids))
}

pub async fn resolve_tracker_ids(
    state: &AppState,
    raw: &Option<String>,
) -> Result<Option<Vec<u32>>, Vec<String>> {
    let trackers = state.store.trackers().await;
    resolve_tracker_tokens(&trackers, raw)
}

/// `GET /api/tws/v1/search` — расширенный структурированный поиск с фильтрами и метаданными.
pub async fn search_v1(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<TwsFilterParams>,
) -> Response {
    if !state
        .verify_api_auth_scoped(&headers, params.apikey.as_deref(), Some("search"))
        .await
    {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Unauthorized or missing 'search' scope" })),
        )
            .into_response();
    }

    let query = params.q.clone().unwrap_or_default().trim().to_string();
    let indexer_ids = match resolve_tracker_ids(&state, &params.trackers).await {
        Ok(ids) => ids,
        Err(unknown) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({
                    "error": format!("Unknown tracker(s): {}", unknown.join(", "))
                })),
            )
                .into_response();
        }
    };

    let outcome = state
        .engine
        .search(SearchRequest {
            query: query.clone(),
            imdb_id: params.imdb_id.clone().filter(|s| !s.trim().is_empty()),
            categories: Vec::new(),
            indexer_ids,
            include_disabled: false,
            ignore_cooldown: false,
            limit: 500,
            bypass_cache: params.bypass_cache.unwrap_or(false),
        })
        .await;

    let total_before_filter = outcome.releases.len();
    let base_url = state.resolve_base_url(&headers);
    let api_key = params.apikey.clone().or_else(|| {
        headers
            .get("x-api-key")
            .and_then(|v| v.to_str().ok())
            .map(ToOwned::to_owned)
    });

    let releases = filter_and_enrich(outcome.releases, &params, &base_url, api_key.as_deref());
    let total = releases.len();

    Json(TwsSearchResponse {
        query,
        total_before_filter,
        total,
        from_cache: outcome.from_cache,
        partial: outcome.partial,
        latency_ms: outcome.total_latency_ms,
        diagnostics: outcome.diagnostics,
        releases,
    })
    .into_response()
}

/// `GET /api/tws/v1/search/stream` — SSE Streaming Search (`event: tracker` + `event: done`).
pub async fn search_stream_v1(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<TwsFilterParams>,
) -> Response {
    let authed = state
        .verify_api_auth_scoped(&headers, params.apikey.as_deref(), Some("search"))
        .await
        || state.verify_admin_session(&headers).await.is_some();

    if !authed {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Unauthorized or missing 'search' scope" })),
        )
            .into_response();
    }

    let indexer_ids = match resolve_tracker_ids(&state, &params.trackers).await {
        Ok(ids) => ids,
        Err(unknown) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({
                    "error": format!("Unknown tracker(s): {}", unknown.join(", "))
                })),
            )
                .into_response();
        }
    };

    let base_url = state.resolve_base_url(&headers);
    let api_key = params.apikey.clone().or_else(|| {
        headers
            .get("x-api-key")
            .and_then(|v| v.to_str().ok())
            .map(ToOwned::to_owned)
    });

    let rx = state.engine.search_stream(SearchRequest {
        query: params.q.clone().unwrap_or_default().trim().to_string(),
        imdb_id: params.imdb_id.clone().filter(|s| !s.trim().is_empty()),
        categories: Vec::new(),
        indexer_ids,
        include_disabled: false,
        ignore_cooldown: false,
        limit: 500,
        bypass_cache: params.bypass_cache.unwrap_or(false),
    });

    let stream = ReceiverStream::new(rx).map(move |ev| -> Result<Event, Infallible> {
        match ev {
            StreamSearchEvent::Tracker {
                diagnostic,
                releases,
            } => {
                let enriched =
                    filter_and_enrich(releases, &params, &base_url, api_key.as_deref());
                let payload = serde_json::json!({
                    "diagnostic": diagnostic,
                    "releases": enriched,
                });
                Ok(Event::default()
                    .event("tracker")
                    .data(payload.to_string()))
            }
            StreamSearchEvent::Done {
                partial,
                total_latency_ms,
            } => {
                let payload = serde_json::json!({
                    "partial": partial,
                    "latencyMs": total_latency_ms,
                });
                Ok(Event::default().event("done").data(payload.to_string()))
            }
        }
    });

    Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(10)))
        .into_response()
}

/// `GET /api/tws/v1/trackers` — список трекеров, capabilities и live-состояния для внешних клиентов.
pub async fn list_trackers_v1(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ApiKeyOnly>,
) -> Response {
    if !state
        .verify_api_auth_scoped(&headers, q.apikey.as_deref(), Some("read_trackers"))
        .await
    {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Unauthorized or missing 'read_trackers' scope" })),
        )
            .into_response();
    }

    let trackers = state.store.trackers().await;
    let mut out = Vec::with_capacity(trackers.len());
    for t in trackers {
        let health = state.engine.health_for(&t).await;
        let capabilities = state.engine.capabilities_for(&t.slug);
        out.push(serde_json::json!({
            "id": t.id,
            "slug": t.slug,
            "name": t.name,
            "enabled": t.enabled,
            "requiresAuth": t.requires_auth,
            "capabilities": capabilities,
            "status": health.status,
            "accessState": health.access_state,
            "lastHttpStatus": health.last_http_status,
            "lastLatencyMs": health.last_latency_ms,
            "avgLatencyMs": health.avg_latency_ms,
            "sessionStatus": health.session_status,
            "retryAfterSecs": health.retry_after_secs,
            "lastError": health.last_error,
        }));
    }
    Json(serde_json::json!({ "trackers": out })).into_response()
}

/// `GET /api/tws/v1/parse?title=...` — отладочный парсер метаданных названия раздачи.
pub async fn parse_title_v1(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ParseQuery>,
) -> Response {
    let authed = state
        .verify_api_auth_scoped(&headers, q.apikey.as_deref(), Some("search"))
        .await
        || state.verify_admin_session(&headers).await.is_some();

    if !authed {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Unauthorized" })),
        )
            .into_response();
    }

    let meta = parse_release_metadata(&q.title);
    Json(serde_json::json!({
        "title": q.title,
        "metadata": meta,
    }))
    .into_response()
}

/// `GET /api/tws/v1/changes?cursor=...&limit=...` — инкрементальная лента изменений (SQLite WAL).
pub async fn changes_v1(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ChangesQuery>,
) -> Response {
    let authed = state
        .verify_api_auth_scoped(&headers, q.apikey.as_deref(), Some("search"))
        .await
        || state.verify_admin_session(&headers).await.is_some();

    if !authed {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Unauthorized" })),
        )
            .into_response();
    }

    let cursor = q.cursor.unwrap_or(0).max(0);
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    match state.history.changes_since_async(cursor, limit).await {
        Ok((events, next_cursor)) => Json(serde_json::json!({
            "cursor": cursor,
            "nextCursor": next_cursor,
            "count": events.len(),
            "events": events,
        }))
        .into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

/// `GET /api/tws/v1/recent?limit=...` — список последних обнаруженных раздач.
pub async fn recent_v1(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<RecentQuery>,
) -> Response {
    let authed = state
        .verify_api_auth_scoped(&headers, q.apikey.as_deref(), Some("search"))
        .await
        || state.verify_admin_session(&headers).await.is_some();

    if !authed {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Unauthorized" })),
        )
            .into_response();
    }

    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    match state.history.recent_releases_async(limit).await {
        Ok(releases) => Json(serde_json::json!({
            "count": releases.len(),
            "releases": releases,
        }))
        .into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

/// `GET /api/tws/v1/rss?limit=...` — RSS 2.0 лента последних обнаруженных раздач.
pub async fn rss_v1(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<RecentQuery>,
) -> Response {
    let authed = state
        .verify_api_auth_scoped(&headers, q.apikey.as_deref(), Some("search"))
        .await
        || state.verify_admin_session(&headers).await.is_some();

    if !authed {
        return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    }

    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    let releases = match state.history.recent_releases_async(limit).await {
        Ok(r) => r,
        Err(err) => return (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()).into_response(),
    };

    let base_url = state.resolve_base_url(&headers);
    let mut xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0">
<channel>
<title>OpenStream TWS — Recent Releases</title>
<link>{}</link>
<description>Recently discovered torrent releases tracked by OpenStream TWS</description>
"#,
        escape_xml(&base_url)
    );
    for rel in releases {
        let link = rel
            .magnet_url
            .as_deref()
            .or(rel.info_url.as_deref())
            .unwrap_or(&rel.guid);
        xml.push_str("<item>\n");
        xml.push_str(&format!("<title>{}</title>\n", escape_xml(&rel.title)));
        xml.push_str(&format!(
            "<guid isPermaLink=\"false\">{}</guid>\n",
            escape_xml(&rel.release_id)
        ));
        xml.push_str(&format!("<link>{}</link>\n", escape_xml(link)));
        xml.push_str(&format!(
            "<category>{}</category>\n",
            escape_xml(&rel.indexer)
        ));
        xml.push_str(&format!(
            "<description>Indexer: {} | Seeders: {} | Size: {} bytes</description>\n",
            escape_xml(&rel.indexer),
            rel.seeders,
            rel.size
        ));
        xml.push_str("</item>\n");
    }
    xml.push_str("</channel>\n</rss>");

    let mut resp_headers = HeaderMap::new();
    resp_headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("application/rss+xml; charset=utf-8"),
    );
    (StatusCode::OK, resp_headers, xml).into_response()
}

fn escape_xml(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_releases_by_quality_hdr_and_studio() {
        let sample = vec![
            TrackerRelease {
                title: "Гарри Поттер / S1E1-2 (2026) WEB-DL 2160p DV HDR10+ Movie Dubbing RUS".to_string(),
                guid: "g1".to_string(),
                info_url: None,
                download_target: None,
                magnet_url: None,
                info_hash: None,
                indexer: "RuTor".to_string(),
                indexer_id: 1,
                size: Some(16_000_000_000),
                seeders: Some(250),
                leechers: Some(10),
                publish_date: None,
                categories: vec![5000],
                imdb_id: None,
            },
            TrackerRelease {
                title: "Гарри Поттер / S1E1-2 (2026) WEB-DL 1080p LostFilm Sub RUS".to_string(),
                guid: "g2".to_string(),
                info_url: None,
                download_target: None,
                magnet_url: None,
                info_hash: None,
                indexer: "RuTor".to_string(),
                indexer_id: 1,
                size: Some(4_000_000_000),
                seeders: Some(120),
                leechers: Some(5),
                publish_date: None,
                categories: vec![5000],
                imdb_id: None,
            },
        ];

        let params = TwsFilterParams {
            quality: Some("2160p".to_string()),
            hdr: Some("dv".to_string()),
            studio: Some("movie dubbing".to_string()),
            ..Default::default()
        };
        let filtered = filter_and_enrich(sample, &params, "http://localhost:9117", None);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].guid, "g1");
        assert_eq!(filtered[0].metadata.resolution.as_deref(), Some("2160p"));
    }

    #[test]
    fn deduplicates_identical_infohash_keeping_highest_seeders() {
        let hash = "0123456789abcdef0123456789abcdef01234567".to_string();
        let sample = vec![
            TrackerRelease {
                title: "Dune (2024) 2160p WEB-DL".to_string(),
                guid: "g1".to_string(),
                info_url: None,
                download_target: None,
                magnet_url: None,
                info_hash: Some(hash.clone()),
                indexer: "RuTor".to_string(),
                indexer_id: 1,
                size: Some(15_000_000_000),
                seeders: Some(80),
                leechers: Some(2),
                publish_date: None,
                categories: vec![2000],
                imdb_id: None,
            },
            TrackerRelease {
                title: "Dune (2024) 2160p WEB-DL".to_string(),
                guid: "g2".to_string(),
                info_url: None,
                download_target: None,
                magnet_url: None,
                info_hash: Some(hash.clone()),
                indexer: "torrent.by".to_string(),
                indexer_id: 8,
                size: Some(15_000_000_000),
                seeders: Some(320),
                leechers: Some(9),
                publish_date: None,
                categories: vec![2000],
                imdb_id: None,
            },
        ];

        let params = TwsFilterParams {
            dedupe: Some(true),
            ..Default::default()
        };
        let res = filter_and_enrich(sample, &params, "http://localhost:9117", None);
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].indexer, "torrent.by");
        assert_eq!(res[0].seeders, 320);
        assert_eq!(res[0].duplicate_count, 2);
        assert_eq!(res[0].alt_indexers, vec!["RuTor".to_string()]);
        assert!(res[0].listing_id.starts_with("tws:"));
        assert_eq!(res[0].release_id, res[0].listing_id);
        assert_eq!(res[0].content_id.as_deref(), Some(format!("btih:{hash}").as_str()));
    }

    #[test]
    fn rejects_unknown_tracker_slugs_instead_of_fallback_to_all() {
        let trackers = crate::storage::default_trackers(12);
        assert_eq!(
            resolve_tracker_tokens(&trackers, &Some("rutor,2".to_string())),
            Ok(Some(vec![1, 2]))
        );
        assert_eq!(
            resolve_tracker_tokens(&trackers, &Some("nonexistent_tracker".to_string())),
            Err(vec!["nonexistent_tracker".to_string()])
        );
        assert_eq!(
            resolve_tracker_tokens(&trackers, &Some("999".to_string())),
            Err(vec!["999".to_string()])
        );
    }
}
