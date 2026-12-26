use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};

use crate::api::AppState;
use crate::models::{SearchRequest, TrackerRelease, TrackerSearchDiagnostic};
use crate::parser::{parse_release_metadata, ReleaseMetadata};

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
    /// Минимальное число сидов
    pub min_seeders: Option<u32>,
    /// Минимальный размер в ГБ
    pub min_size_gb: Option<f64>,
    /// Максимальный размер в ГБ
    pub max_size_gb: Option<f64>,
    /// Сортировка: `seeders` (по умолчанию) | `size` | `date` | `relevance`
    pub sort: Option<String>,
    pub limit: Option<usize>,
    pub bypass_cache: Option<bool>,
    pub apikey: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TwsReleaseDto {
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
    pub metadata: ReleaseMetadata,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TwsSearchResponse {
    pub query: String,
    pub total_before_filter: usize,
    pub total: usize,
    pub from_cache: bool,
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

fn split_csv_lower(raw: &Option<String>) -> Vec<String> {
    raw.as_deref()
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Применяет фильтры и сортировку к списку раздач, обогащая их распарсенными метаданными.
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
            if let Some(min_s) = params.min_seeders {
                if rel.seeders.unwrap_or(0) < min_s {
                    return None;
                }
            }
            if let Some(min_b) = min_bytes {
                if rel.size.unwrap_or(0) < min_b {
                    return None;
                }
            }
            if let Some(max_b) = max_bytes {
                let sz = rel.size.unwrap_or(0);
                if sz > 0 && sz > max_b {
                    return None;
                }
            }
            if let Some(req_season) = params.season {
                if meta.season != Some(req_season) {
                    return None;
                }
            }
            if let Some(req_subs) = params.subtitles {
                if meta.has_subtitles != req_subs {
                    return None;
                }
            }
            if !qualities.is_empty() {
                let Some(ref res) = meta.resolution else {
                    return None;
                };
                if !qualities.iter().any(|q| res.eq_ignore_ascii_case(q)) {
                    return None;
                }
            }
            if !hdrs.is_empty() {
                let matched = hdrs.iter().any(|want| {
                    if want == "sdr" {
                        meta.hdr.is_empty() || meta.hdr.iter().any(|h| h.eq_ignore_ascii_case("sdr"))
                    } else {
                        meta.hdr.iter().any(|h| h.eq_ignore_ascii_case(want))
                    }
                });
                if !matched {
                    return None;
                }
            }
            if !sources.is_empty() {
                let Some(ref src) = meta.source else {
                    return None;
                };
                if !sources.iter().any(|s| src.eq_ignore_ascii_case(s)) {
                    return None;
                }
            }
            if !audios.is_empty() {
                let matched = audios.iter().any(|want| {
                    meta.audio_languages.iter().any(|l| l.eq_ignore_ascii_case(want))
                        || meta.audio_types.iter().any(|t| t.eq_ignore_ascii_case(want))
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
                metadata: meta,
            })
        })
        .collect();

    match params.sort.as_deref().unwrap_or("seeders") {
        "size" => items.sort_by(|a, b| b.size.cmp(&a.size)),
        "size_asc" => items.sort_by(|a, b| a.size.cmp(&b.size)),
        "date" => items.sort_by(|a, b| b.publish_date.cmp(&a.publish_date)),
        "relevance" => {}
        _ => items.sort_by(|a, b| b.seeders.cmp(&a.seeders).then_with(|| b.size.cmp(&a.size))),
    }

    let limit = params.limit.unwrap_or(200).clamp(1, 500);
    items.truncate(limit);
    items
}

pub async fn resolve_tracker_ids(state: &AppState, raw: &Option<String>) -> Option<Vec<u32>> {
    let tokens = split_csv_lower(raw);
    if tokens.is_empty() {
        return None;
    }
    let trackers = state.store.trackers().await;
    let mut ids = Vec::new();
    for tok in tokens {
        if let Ok(num) = tok.parse::<u32>() {
            ids.push(num);
        } else if let Some(found) = trackers.iter().find(|t| t.slug.eq_ignore_ascii_case(&tok)) {
            ids.push(found.id);
        }
    }
    if ids.is_empty() {
        None
    } else {
        Some(ids)
    }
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
    let indexer_ids = resolve_tracker_ids(&state, &params.trackers).await;

    let outcome = state
        .engine
        .search(SearchRequest {
            query: query.clone(),
            imdb_id: params.imdb_id.clone().filter(|s| !s.trim().is_empty()),
            categories: Vec::new(),
            indexer_ids,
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

    let releases = filter_and_enrich(
        outcome.releases,
        &params,
        &base_url,
        api_key.as_deref(),
    );
    let total = releases.len();

    Json(TwsSearchResponse {
        query,
        total_before_filter,
        total,
        from_cache: outcome.from_cache,
        latency_ms: outcome.total_latency_ms,
        diagnostics: outcome.diagnostics,
        releases,
    })
    .into_response()
}

/// `GET /api/tws/v1/trackers` — список трекеров и их live-состояния для внешних клиентов.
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
        out.push(serde_json::json!({
            "id": t.id,
            "slug": t.slug,
            "name": t.name,
            "enabled": t.enabled,
            "requiresAuth": t.requires_auth,
            "status": health.status,
            "lastLatencyMs": health.last_latency_ms,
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
}
