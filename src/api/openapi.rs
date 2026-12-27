use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::IntoResponse;

use crate::api::AppState;

/// `GET /api/tws/v1/openapi.json` — полная спецификация OpenAPI 3.1.
pub async fn openapi_spec(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    let base_url = state.resolve_base_url(&headers);
    Json(serde_json::json!({
        "openapi": "3.1.0",
        "info": {
            "title": "OpenStream TWS API",
            "version": env!("CARGO_PKG_VERSION"),
            "description": "Lightweight, API-first Torrent Discovery Engine written in Rust (Native API v1, Prowlarr-compatible API, Torznab XML, SSE Streaming, Changes Feed, Prometheus Metrics & MCP Server)."
        },
        "servers": [{ "url": base_url }],
        "components": {
            "securitySchemes": {
                "DownloadGrant": { "type": "apiKey", "in": "header", "name": "X-TWS-Download-Grant" },
                "ApiKeyHeader": { "type": "apiKey", "in": "header", "name": "X-Api-Key" },
                "ApiKeyQuery": { "type": "apiKey", "in": "query", "name": "apikey" }
            }
        },
        "security": [{ "ApiKeyHeader": [] }, { "ApiKeyQuery": [] }],
        "paths": {
            "/ping": {
                "get": { "summary": "Liveness probe", "security": [], "responses": { "200": { "description": "OK" } } }
            },
            "/healthz": {
                "get": { "summary": "Readiness & telemetry summary", "security": [], "responses": { "200": { "description": "Health snapshot" } } }
            },
            "/api/tws/v1/search": {
                "get": {
                    "summary": "Structured torrent search with metadata parsing, server-side filters and optional infoHash deduplication",
                    "parameters": [
                        { "name": "q", "in": "query", "schema": { "type": "string" } },
                        { "name": "imdb_id", "in": "query", "schema": { "type": "string" } },
                        { "name": "trackers", "in": "query", "schema": { "type": "string" }, "description": "CSV of tracker IDs or slugs" },
                        { "name": "quality", "in": "query", "schema": { "type": "string" } },
                        { "name": "hdr", "in": "query", "schema": { "type": "string" } },
                        { "name": "source", "in": "query", "schema": { "type": "string" } },
                        { "name": "audio", "in": "query", "schema": { "type": "string" } },
                        { "name": "studio", "in": "query", "schema": { "type": "string" } },
                        { "name": "subtitles", "in": "query", "schema": { "type": "boolean" } },
                        { "name": "season", "in": "query", "schema": { "type": "integer" } },
                        { "name": "only_video", "in": "query", "schema": { "type": "boolean" } },
                        { "name": "dedupe", "in": "query", "schema": { "type": "boolean" } },
                        { "name": "min_seeders", "in": "query", "schema": { "type": "integer" } },
                        { "name": "sort", "in": "query", "schema": { "type": "string", "enum": ["seeders", "size", "size_asc", "date", "relevance"] } },
                        { "name": "limit", "in": "query", "schema": { "type": "integer", "default": 200 } },
                        { "name": "bypass_cache", "in": "query", "schema": { "type": "boolean" } }
                    ],
                    "responses": {
                        "200": { "description": "Search response with releases, metadata and per-tracker diagnostics" },
                        "400": { "description": "Unknown tracker slug or ID" },
                        "401": { "description": "Unauthorized" }
                    }
                }
            },
            "/api/tws/v1/search/stream": {
                "get": {
                    "summary": "События tracker содержат предварительную выдачу, done.releases — итог по всем источникам",
                    "parameters": [
                        { "name": "q", "in": "query", "schema": { "type": "string" } },
                        { "name": "imdb_id", "in": "query", "schema": { "type": "string" } },
                        { "name": "trackers", "in": "query", "schema": { "type": "string" } }
                    ],
                    "responses": { "200": { "description": "text/event-stream" } }
                }
            },
            "/api/tws/v1/trackers": {
                "get": {
                    "summary": "List trackers with Capabilities and Adaptive Transport AccessState health",
                    "responses": { "200": { "description": "Trackers list" } }
                }
            },
            "/api/tws/v1/parse": {
                "get": {
                    "summary": "Parse arbitrary release title using openstream-release-parser v2.0",
                    "parameters": [{ "name": "title", "in": "query", "required": true, "schema": { "type": "string" } }],
                    "responses": { "200": { "description": "Parsed ReleaseMetadata" } }
                }
            },
            "/api/tws/v1/changes": {
                "get": {
                    "summary": "Incremental release change feed backed by SQLite WAL (`release.created`, `release.updated`, `release.episodes_added`, `release.infohash_changed`)",
                    "parameters": [
                        { "name": "cursor", "in": "query", "schema": { "type": "integer", "default": 0 } },
                        { "name": "limit", "in": "query", "schema": { "type": "integer", "default": 100 } }
                    ],
                    "responses": { "200": { "description": "Change events and nextCursor" } }
                }
            },
            "/api/tws/v1/recent": {
                "get": {
                    "summary": "Recently discovered releases across all trackers",
                    "parameters": [{ "name": "limit", "in": "query", "schema": { "type": "integer", "default": 50 } }],
                    "responses": { "200": { "description": "Recent releases" } }
                }
            },
            "/api/tws/v1/rss": {
                "get": {
                    "summary": "RSS 2.0 feed of recently discovered releases",
                    "parameters": [{ "name": "limit", "in": "query", "schema": { "type": "integer", "default": 50 } }],
                    "responses": { "200": { "description": "application/rss+xml" } }
                }
            },
            "/api/v1/system/status": {
                "get": { "summary": "Prowlarr-compatible system status", "responses": { "200": { "description": "Status object" } } }
            },
            "/api/v1/search": {
                "get": { "summary": "Prowlarr-compatible search (supports ?includeMetadata=true)", "responses": { "200": { "description": "Array of ProwlarrReleaseDto" } } }
            },
            "/{indexerId}/download": {
                "get": {
                    "summary": "Загрузка с правом download или временным разрешением на конкретную раздачу",
                    "security": [{"ApiKeyHeader":[]},{"ApiKeyQuery":[]},{"DownloadGrant":[]}],
                    "parameters": [
                        { "name": "indexerId", "in": "path", "required": true, "schema": { "type": "integer" } },
                        { "name": "guid", "in": "query", "required": true, "schema": { "type": "string" } }
                    ],
                    "responses": {
                        "200": { "description": "application/x-bittorrent" },
                        "302": { "description": "Redirect to magnet URI" }
                    }
                }
            },
            "/torznab/all/api": {
                "get": { "summary": "Aggregated Torznab XML endpoint (`caps`, `search`, `tvsearch`, `movie`)", "responses": { "200": { "description": "Torznab XML" } } }
            },
            "/metrics": {
                "get": { "summary": "Prometheus Exposition Format 0.0.4 metrics", "responses": { "200": { "description": "text/plain" } } }
            },
            "/mcp": {
                "get": {
                    "summary": "MCP Streamable HTTP discovery metadata",
                    "security": [],
                    "responses": { "200": { "description": "Server capabilities metadata" } }
                },
                "post": {
                    "summary": "Model Context Protocol (MCP) JSON-RPC 2.0 Streamable HTTP server (`tools`, `resources`, `prompts`)",
                    "responses": { "200": { "description": "JSON-RPC 2.0 response" } }
                }
            }
        }
    }))
}
