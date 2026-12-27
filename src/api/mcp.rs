use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::api::AppState;
use crate::api::tws::{TwsFilterParams, filter_and_enrich, resolve_tracker_ids};
use crate::models::SearchRequest;
use crate::parser::parse_release_metadata;

#[derive(Debug, Deserialize)]
pub struct JsonRpcRequest {
    pub jsonrpc: Option<String>,
    pub id: Option<Value>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

fn rpc_ok(id: Option<Value>, result: Value) -> Response {
    Json(json!({
        "jsonrpc": "2.0",
        "id": id.unwrap_or(Value::Null),
        "result": result,
    }))
    .into_response()
}

fn rpc_err(id: Option<Value>, code: i32, message: impl Into<String>) -> Response {
    Json(json!({
        "jsonrpc": "2.0",
        "id": id.unwrap_or(Value::Null),
        "error": { "code": code, "message": message.into() },
    }))
    .into_response()
}

fn extract_bearer_or_api_key(headers: &HeaderMap) -> Option<String> {
    if let Some(k) = headers.get("x-api-key").and_then(|v| v.to_str().ok()) {
        let trimmed = k.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    if let Some(auth) = headers.get("authorization").and_then(|v| v.to_str().ok())
        && let Some(token) = auth
            .strip_prefix("Bearer ")
            .or_else(|| auth.strip_prefix("bearer "))
    {
        let trimmed = token.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    None
}

/// `GET /mcp` — discovery metadata для Streamable HTTP MCP клиентов.
pub async fn mcp_info() -> impl IntoResponse {
    (
        StatusCode::OK,
        Json(json!({
            "name": "openstream-tws",
            "version": env!("CARGO_PKG_VERSION"),
            "transport": "streamable-http",
            "protocolVersions": ["2025-03-26", "2024-11-05"],
            "endpoint": "/mcp",
            "auth": "Pass X-Api-Key or Authorization: Bearer <key> on POST /mcp"
        })),
    )
}

/// `POST /mcp` — встроенный Model Context Protocol (MCP) JSON-RPC 2.0 сервер.
/// Поддерживает `tools`, `resources` и `prompts` для полной совместимости с Claude Desktop, Cursor и Antigravity.
pub async fn handle_mcp(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<JsonRpcRequest>,
) -> Response {
    let api_key = extract_bearer_or_api_key(&headers);
    let scope = match req.method.as_str() {
        "tools/call" if req.params["name"] == "tws_list_trackers" => "read_trackers",
        "resources/read" if req.params["uri"] == "tws://trackers" => "read_trackers",
        "initialize"
        | "notifications/initialized"
        | "ping"
        | "tools/list"
        | "resources/list"
        | "prompts/list" => "",
        _ => "search",
    };
    let authed = match api_key.as_deref() {
        Some(k) => {
            state
                .store
                .verify_api_key_with_scope(k, (!scope.is_empty()).then_some(scope))
                .await
        }
        None => state.verify_admin_session(&headers).await.is_some(),
    };
    if !authed {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({
                "jsonrpc": "2.0",
                "id": req.id.unwrap_or(Value::Null),
                "error": { "code": -32001, "message": "Unauthorized: pass X-Api-Key or Authorization: Bearer <key>" }
            })),
        )
            .into_response();
    }

    if req.jsonrpc.as_deref().unwrap_or("2.0") != "2.0" {
        return rpc_err(req.id, -32600, "Invalid JSON-RPC version (expected 2.0)");
    }

    match req.method.as_str() {
        "initialize" => {
            let client_ver = req
                .params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or("2025-03-26");
            let negotiated = if client_ver == "2024-11-05" {
                "2024-11-05"
            } else {
                "2025-03-26"
            };
            rpc_ok(
                req.id,
                json!({
                    "protocolVersion": negotiated,
                    "capabilities": {
                        "tools": { "listChanged": false },
                        "resources": { "subscribe": false, "listChanged": false },
                        "prompts": { "listChanged": false }
                    },
                    "serverInfo": {
                        "name": "openstream-tws",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }),
            )
        }
        "notifications/initialized" => StatusCode::NO_CONTENT.into_response(),
        "ping" => rpc_ok(req.id, json!({})),
        "tools/list" => rpc_ok(req.id, json!({ "tools": mcp_tools_schema() })),
        "resources/list" => rpc_ok(req.id, json!({ "resources": mcp_resources_schema() })),
        "resources/read" => {
            let uri = req
                .params
                .get("uri")
                .and_then(Value::as_str)
                .unwrap_or_default();
            match read_resource(&state, uri).await {
                Ok(text) => rpc_ok(
                    req.id,
                    json!({
                        "contents": [{
                            "uri": uri,
                            "mimeType": "application/json",
                            "text": text
                        }]
                    }),
                ),
                Err(msg) => rpc_err(req.id, -32002, msg),
            }
        }
        "prompts/list" => rpc_ok(req.id, json!({ "prompts": mcp_prompts_schema() })),
        "prompts/get" => {
            let name = req
                .params
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let args = req
                .params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match build_prompt(name, &args) {
                Some(res) => rpc_ok(req.id, res),
                None => rpc_err(req.id, -32602, format!("Unknown prompt: {name}")),
            }
        }
        "tools/call" => {
            let name = req
                .params
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let args = req
                .params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));

            match dispatch_tool(&state, &headers, name, args).await {
                Ok(payload) => rpc_ok(
                    req.id,
                    json!({
                        "content": [{
                            "type": "text",
                            "text": serde_json::to_string_pretty(&payload).unwrap_or_default()
                        }],
                        "structuredContent": payload,
                        "isError": false
                    }),
                ),
                Err(err) => rpc_ok(
                    req.id,
                    json!({
                        "content": [{ "type": "text", "text": err }],
                        "isError": true
                    }),
                ),
            }
        }
        other => rpc_err(req.id, -32601, format!("Method not found: {other}")),
    }
}

fn mcp_resources_schema() -> Value {
    json!([
        {
            "uri": "tws://trackers",
            "name": "Configured Trackers & Health",
            "description": "Live Adaptive Transport health, AccessState and capabilities of all configured trackers.",
            "mimeType": "application/json"
        },
        {
            "uri": "tws://recent",
            "name": "Recent Releases",
            "description": "Latest 50 releases stored in SQLite WAL history.",
            "mimeType": "application/json"
        },
        {
            "uri": "tws://feed",
            "name": "Tracker Feed Engine Status",
            "description": "Autonomous background polling status and statistics.",
            "mimeType": "application/json"
        }
    ])
}

async fn read_resource(state: &AppState, uri: &str) -> Result<String, String> {
    match uri {
        "tws://trackers" => {
            let trackers = state.store.trackers().await;
            let mut list = Vec::with_capacity(trackers.len());
            for t in trackers {
                let h = state.engine.health_for(&t).await;
                let caps = state.engine.capabilities_for(&t.slug);
                list.push(json!({
                    "id": t.id,
                    "slug": t.slug,
                    "name": t.name,
                    "enabled": t.enabled,
                    "status": h.status,
                    "accessState": h.access_state,
                    "avgLatencyMs": h.avg_latency_ms,
                    "capabilities": caps,
                }));
            }
            Ok(serde_json::to_string_pretty(&json!({ "trackers": list })).unwrap_or_default())
        }
        "tws://recent" => {
            let releases = state
                .history
                .recent_releases_async(50)
                .await
                .map_err(|e| e.to_string())?;
            Ok(serde_json::to_string_pretty(&json!({ "releases": releases })).unwrap_or_default())
        }
        "tws://feed" => {
            let st = state.feed.status().await;
            Ok(serde_json::to_string_pretty(&st).unwrap_or_default())
        }
        _ => Err(format!("Resource not found: {uri}")),
    }
}

fn mcp_prompts_schema() -> Value {
    json!([
        {
            "name": "find_best_release",
            "description": "Find the highest-quality Russian dubbed or subbed release for a movie or TV series.",
            "arguments": [
                { "name": "title", "description": "Movie or series title", "required": true },
                { "name": "quality", "description": "Preferred resolution (2160p, 1080p)", "required": false }
            ]
        }
    ])
}

fn build_prompt(name: &str, args: &Value) -> Option<Value> {
    match name {
        "find_best_release" => {
            let title = args.get("title").and_then(Value::as_str).unwrap_or("Dune");
            let quality = args
                .get("quality")
                .and_then(Value::as_str)
                .unwrap_or("2160p,1080p");
            Some(json!({
                "description": "Find best release via OpenStream TWS",
                "messages": [{
                    "role": "user",
                    "content": {
                        "type": "text",
                        "text": format!(
                            "Use tws_search with q=\"{title}\", quality=\"{quality}\", dedupe=true and recommend the top 3 releases by seeders, audio studio and HDR profile."
                        )
                    }
                }]
            }))
        }
        _ => None,
    }
}

fn mcp_tools_schema() -> Value {
    json!([
        {
            "name": "tws_search",
            "description": "Search torrent releases across enabled OpenStream TWS trackers with metadata parsing, server-side filters and infoHash deduplication.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "q": { "type": "string", "description": "Search query" },
                    "imdb_id": { "type": "string", "description": "Optional IMDb ID (tt...)" },
                    "trackers": { "type": "string", "description": "Optional CSV of tracker slugs or IDs" },
                    "quality": { "type": "string", "description": "e.g. 2160p,1080p" },
                    "hdr": { "type": "string", "description": "e.g. dv,hdr10+,hdr,sdr" },
                    "audio": { "type": "string", "description": "e.g. ru,dub,mvo" },
                    "studio": { "type": "string", "description": "Voice studio substring" },
                    "dedupe": { "type": "boolean", "description": "Deduplicate identical infoHashes across trackers" },
                    "limit": { "type": "integer", "default": 25 }
                }
            }
        },
        {
            "name": "tws_parse_title",
            "description": "Parse a torrent release title into structured metadata (resolution, HDR/DV, audio codecs/channels, season/episodes, release group, confidence).",
            "inputSchema": {
                "type": "object",
                "required": ["title"],
                "properties": {
                    "title": { "type": "string" }
                }
            }
        },
        {
            "name": "tws_list_trackers",
            "description": "List configured trackers with their capabilities and live Adaptive Transport health/AccessState.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "tws_changes",
            "description": "Fetch incremental release change events (created, updated, episodes_added, infohash_changed) since cursor.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "cursor": { "type": "integer", "default": 0 },
                    "limit": { "type": "integer", "default": 50 }
                }
            }
        },
        {
            "name": "tws_recent",
            "description": "Fetch recently discovered releases stored in SQLite WAL history.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "limit": { "type": "integer", "default": 25 }
                }
            }
        }
    ])
}

async fn dispatch_tool(
    state: &AppState,
    headers: &HeaderMap,
    name: &str,
    args: Value,
) -> Result<Value, String> {
    match name {
        "tws_parse_title" => {
            let title = args
                .get("title")
                .and_then(Value::as_str)
                .ok_or_else(|| "Missing 'title' argument".to_string())?;
            Ok(json!({
                "title": title,
                "metadata": parse_release_metadata(title),
            }))
        }
        "tws_list_trackers" => {
            let trackers = state.store.trackers().await;
            let mut list = Vec::with_capacity(trackers.len());
            for t in trackers {
                let h = state.engine.health_for(&t).await;
                let caps = state.engine.capabilities_for(&t.slug);
                list.push(json!({
                    "id": t.id,
                    "slug": t.slug,
                    "name": t.name,
                    "enabled": t.enabled,
                    "status": h.status,
                    "accessState": h.access_state,
                    "avgLatencyMs": h.avg_latency_ms,
                    "capabilities": caps,
                }));
            }
            Ok(json!({ "trackers": list }))
        }
        "tws_changes" => {
            let cursor = args.get("cursor").and_then(Value::as_i64).unwrap_or(0);
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(50) as usize;
            let (events, next_cursor) = state
                .history
                .changes_since_async(cursor, limit)
                .await
                .map_err(|e| e.to_string())?;
            Ok(json!({ "cursor": cursor, "nextCursor": next_cursor, "events": events }))
        }
        "tws_recent" => {
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(25) as usize;
            let releases = state
                .history
                .recent_releases_async(limit)
                .await
                .map_err(|e| e.to_string())?;
            Ok(json!({ "releases": releases }))
        }
        "tws_search" => {
            let params: TwsFilterParams =
                serde_json::from_value(args).map_err(|e| format!("Invalid search args: {e}"))?;
            let indexer_ids = resolve_tracker_ids(state, &params.trackers)
                .await
                .map_err(|unknown| format!("Unknown tracker(s): {}", unknown.join(", ")))?;
            let query = params.q.clone().unwrap_or_default().trim().to_string();
            let outcome = state
                .engine
                .search(SearchRequest {
                    query: query.clone(),
                    imdb_id: params.imdb_id.clone().filter(|s| !s.trim().is_empty()),
                    categories: Vec::new(),
                    indexer_ids,
                    include_disabled: false,
                    ignore_cooldown: false,
                    limit: 0,
                    bypass_cache: params.bypass_cache.unwrap_or(false),
                })
                .await;
            let base_url = state.resolve_base_url(headers);
            let releases = filter_and_enrich(outcome.releases, &params, &base_url);
            Ok(json!({
                "query": query,
                "total": releases.len(),
                "partial": outcome.partial,
                "fromCache": outcome.from_cache,
                "latencyMs": outcome.total_latency_ms,
                "diagnostics": outcome.diagnostics,
                "releases": releases,
            }))
        }
        other => Err(format!("Unknown tool: {other}")),
    }
}
