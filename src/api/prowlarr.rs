use axum::extract::{Path, Query, State};
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE, LOCATION};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;

use crate::api::AppState;
use crate::models::{DownloadArtifact, ProwlarrCategoryDto, ProwlarrReleaseDto, SearchRequest};
use crate::parser::parse_release_metadata;

#[derive(Debug, Deserialize)]
pub struct ApiKeyQuery {
    pub apikey: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ProwlarrSearchParams {
    pub query: Option<String>,
    #[serde(rename = "imdbId")]
    pub imdb_id: Option<String>,
    pub apikey: Option<String>,
    pub limit: Option<usize>,
    #[serde(default)]
    pub categories: Option<String>,
    #[serde(rename = "includeMetadata")]
    pub include_metadata: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct ProwlarrDownloadParams {
    pub guid: Option<String>,
    pub link: Option<String>,
    pub apikey: Option<String>,
}

pub async fn system_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ApiKeyQuery>,
) -> Response {
    if !state.verify_api_auth(&headers, q.apikey.as_deref()).await {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Unauthorized" })),
        )
            .into_response();
    }

    Json(serde_json::json!({
        "appName": "OpenStream TWS",
        "instanceName": "OpenStream TWS",
        "version": env!("CARGO_PKG_VERSION"),
        "startTime": state.engine.started_at().to_rfc3339(),
        "isProduction": true,
        "osName": std::env::consts::OS,
    }))
    .into_response()
}

pub async fn search(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<ProwlarrSearchParams>,
) -> Response {
    if !state
        .verify_api_auth_scoped(&headers, params.apikey.as_deref(), Some("search"))
        .await
    {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Unauthorized" })),
        )
            .into_response();
    }

    let query = params.query.unwrap_or_default().trim().to_string();
    let imdb_id = params.imdb_id.filter(|s| !s.trim().is_empty());
    let limit = params.limit.unwrap_or(200).clamp(1, 500);
    let categories: Vec<u32> = params
        .categories
        .unwrap_or_default()
        .split(',')
        .filter_map(|s| s.trim().parse::<u32>().ok())
        .collect();

    let outcome = state
        .engine
        .search(SearchRequest {
            query,
            imdb_id,
            categories,
            indexer_ids: None,
            include_disabled: false,
            ignore_cooldown: false,
            limit,
            bypass_cache: false,
        })
        .await;

    let base_url = state.resolve_base_url(&headers);
    let api_key = params
        .apikey
        .or_else(|| {
            headers
                .get("x-api-key")
                .and_then(|v| v.to_str().ok())
                .map(ToOwned::to_owned)
        })
        .unwrap_or_default();

    let include_meta = params.include_metadata.unwrap_or(false);
    let dtos: Vec<ProwlarrReleaseDto> = outcome
        .releases
        .into_iter()
        .map(|rel| {
            let metadata = if include_meta {
                Some(parse_release_metadata(&rel.title))
            } else {
                None
            };
            let dl_target = rel.download_target.as_deref().unwrap_or(&rel.guid);
            let download_url = if dl_target.starts_with("magnet:") {
                None
            } else {
                Some(format!(
                    "{}/{}/download?apikey={}&guid={}",
                    base_url,
                    rel.indexer_id,
                    urlencoding::encode(&api_key),
                    urlencoding::encode(dl_target)
                ))
            };
            let categories = rel
                .categories
                .iter()
                .map(|&id| ProwlarrCategoryDto {
                    id,
                    name: if (5000..6000).contains(&id) {
                        "TV".to_string()
                    } else {
                        "Movies".to_string()
                    },
                })
                .collect();

            ProwlarrReleaseDto {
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
                protocol: "torrent".to_string(),
                categories,
                imdb_id: rel.imdb_id,
                metadata,
            }
        })
        .collect();

    Json(dtos).into_response()
}

pub async fn download(
    State(state): State<AppState>,
    Path(indexer_id): Path<u32>,
    headers: HeaderMap,
    Query(params): Query<ProwlarrDownloadParams>,
) -> Response {
    if !state
        .verify_api_auth_scoped(&headers, params.apikey.as_deref(), Some("download"))
        .await
    {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Unauthorized" })),
        )
            .into_response();
    }

    let Some(target) = params.guid.or(params.link).filter(|s| !s.trim().is_empty()) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Missing guid parameter" })),
        )
            .into_response();
    };

    match state.engine.download(indexer_id, &target).await {
        Ok(DownloadArtifact::Magnet(magnet)) => {
            let mut resp_headers = HeaderMap::new();
            if let Ok(val) = HeaderValue::from_str(&magnet) {
                resp_headers.insert(LOCATION, val);
            }
            (StatusCode::FOUND, resp_headers).into_response()
        }
        Ok(DownloadArtifact::TorrentBytes { bytes, filename }) => {
            let mut resp_headers = HeaderMap::new();
            resp_headers.insert(
                CONTENT_TYPE,
                HeaderValue::from_static("application/x-bittorrent"),
            );
            if let Ok(val) =
                HeaderValue::from_str(&format!("attachment; filename=\"{filename}\""))
            {
                resp_headers.insert(CONTENT_DISPOSITION, val);
            }
            (StatusCode::OK, resp_headers, bytes).into_response()
        }
        Err(err) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}
