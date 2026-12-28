use std::net::SocketAddr;

use axum::Json;
use axum::extract::{ConnectInfo, Path, Query, State};
use axum::http::header::{RETRY_AFTER, SET_COOKIE};
use axum::http::{Extensions, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;

use crate::api::tws::{TwsFilterParams, TwsSearchResponse, filter_and_enrich, resolve_tracker_ids};
use crate::api::{ADMIN_SESSION_COOKIE, AppState};
use crate::models::{AutoTestConfig, SearchRequest, TrackerConfig, TrackerPublicView};
use crate::security::{
    constant_time_secret_eq, evaluate_security_posture, extract_client_ip, validate_mirror_url,
    validate_proxy_url,
};
use crate::trackers::declarative::{
    catalog_templates, delete_declarative_yaml, load_declarative_specs, save_declarative_yaml,
};
use crate::transport::normalize_imported_cookie;

#[derive(Debug, Deserialize)]
pub struct LoginBody {
    pub username: String,
    pub password: String,
}

#[derive(Debug, Deserialize)]
pub struct UpdateTrackerBody {
    pub enabled: Option<bool>,
    pub mirrors: Option<Vec<String>>,
    pub proxy_url: Option<String>,
    pub allow_insecure_tls: Option<bool>,
    pub timeout_secs: Option<u64>,
    pub rate_limit_per_min: Option<u32>,
    pub feed_interval_secs: Option<u64>,
    pub clear_feed_interval: Option<bool>,
    pub external_gateway_url: Option<String>,
    pub external_gateway_token: Option<String>,
    pub clear_external_gateway_token: Option<bool>,
    pub username: Option<String>,
    pub password: Option<String>,
    pub clear_password: Option<bool>,
    pub cookie: Option<String>,
    pub clear_cookie: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct CreateWebhookBody {
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub events: Vec<String>,
    pub query_filter: Option<String>,
    pub secret: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ToggleWebhookBody {
    pub enabled: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAutoTestBody {
    pub enabled: Option<bool>,
    pub interval_mins: Option<u64>,
    pub mode: Option<String>,
    pub test_query: Option<String>,
    pub include_disabled: Option<bool>,
    pub auto_relogin_on_expired: Option<bool>,
    pub auto_disable_after_failures: Option<u32>,
    pub tracker_ids: Option<Vec<u32>>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RunAutoTestBody {
    #[serde(default)]
    pub ignore_cooldown: bool,
}

#[derive(Debug, Deserialize)]
pub struct SaveAdapterBody {
    pub yaml: String,
}

#[derive(Debug, Deserialize)]
pub struct CreateApiKeyBody {
    pub name: String,
    pub scopes: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
pub struct LogsQuery {
    pub limit: Option<usize>,
}

fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(serde_json::json!({ "error": "Admin authentication required" })),
    )
        .into_response()
}

fn auth_err(status: StatusCode) -> Response {
    let msg = if status == StatusCode::FORBIDDEN {
        "Invalid or missing CSRF token"
    } else {
        "Admin authentication required"
    };
    (status, Json(serde_json::json!({ "error": msg }))).into_response()
}

async fn to_public_view(state: &AppState, t: TrackerConfig) -> TrackerPublicView {
    let health = state.engine.health_for(&t).await;
    let capabilities = state.engine.capabilities_for(&t.slug);
    let gateway_status = match t.external_gateway_url.as_deref() {
        None => "disabled",
        Some(url) if state.store.gateway_policy.authorize(url).is_err() => "blocked",
        Some(_)
            if t.external_gateway_token_enc.is_some()
                && state
                    .store
                    .decrypt_opt(&t.external_gateway_token_enc)
                    .is_none() =>
        {
            "token_error"
        }
        Some(_) => "allowed",
    };
    TrackerPublicView {
        id: t.id,
        slug: t.slug,
        name: t.name,
        enabled: t.enabled,
        requires_auth: t.requires_auth,
        mirrors: t.mirrors,
        proxy_url: t.proxy_url.map(|_| "••••••••".to_string()),
        allow_insecure_tls: t.allow_insecure_tls,
        timeout_secs: t.timeout_secs,
        rate_limit_per_min: t.rate_limit_per_min,
        feed_interval_secs: t.feed_interval_secs,
        external_gateway_url: t.external_gateway_url,
        has_external_gateway_token: t.external_gateway_token_enc.is_some(),
        gateway_status,
        search_deadline_ms: state.config.search_deadline_ms,
        username: t.username,
        has_password: t.password_enc.is_some(),
        has_cookie: t.cookie_enc.is_some(),
        has_session: t.session_cookie_enc.is_some(),
        session_updated_at: t.session_updated_at,
        capabilities,
        health,
    }
}

pub async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    extensions: Extensions,
    Json(body): Json<LoginBody>,
) -> Response {
    let peer_ip = extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ci| ci.0.ip());
    let ip = extract_client_ip(&headers, peer_ip, &state.config);
    if let Some(retry_after) = state.login_limiter.check_locked(&ip).await {
        let mut resp_headers = HeaderMap::new();
        if let Ok(val) = HeaderValue::from_str(&retry_after.to_string()) {
            resp_headers.insert(RETRY_AFTER, val);
        }
        return (
            StatusCode::TOO_MANY_REQUESTS,
            resp_headers,
            Json(serde_json::json!({
                "error": "Too many failed login attempts",
                "retryAfterSecs": retry_after,
            })),
        )
            .into_response();
    }

    let user_ok = constant_time_secret_eq(body.username.trim(), &state.config.admin_user);
    let pass_ok = constant_time_secret_eq(&body.password, &state.config.admin_password);
    if !user_ok || !pass_ok {
        let locked = state.login_limiter.record_failure(&ip).await;
        state
            .engine
            .push_log(
                "warn",
                "security",
                format!("Failed admin login attempt from {ip}"),
            )
            .await;
        if let Some(retry_after) = locked {
            let mut resp_headers = HeaderMap::new();
            if let Ok(val) = HeaderValue::from_str(&retry_after.to_string()) {
                resp_headers.insert(RETRY_AFTER, val);
            }
            return (
                StatusCode::TOO_MANY_REQUESTS,
                resp_headers,
                Json(serde_json::json!({
                    "error": "Too many failed login attempts",
                    "retryAfterSecs": retry_after,
                })),
            )
                .into_response();
        }
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Invalid username or password" })),
        )
            .into_response();
    }

    state.login_limiter.reset(&ip).await;
    let (token, csrf_token) = state.create_admin_session(ip.clone()).await;
    state
        .engine
        .push_log("info", "security", format!("Admin logged in from {ip}"))
        .await;

    let secure_attr = if state.is_https_request(&headers) {
        "; Secure"
    } else {
        ""
    };
    let mut resp_headers = HeaderMap::new();
    let cookie = format!(
        "{ADMIN_SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age=604800{secure_attr}"
    );
    if let Ok(val) = HeaderValue::from_str(&cookie) {
        resp_headers.insert(SET_COOKIE, val);
    }
    (
        StatusCode::OK,
        resp_headers,
        Json(serde_json::json!({
            "ok": true,
            "username": state.config.admin_user,
            "csrfToken": csrf_token,
        })),
    )
        .into_response()
}

pub async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(code) = state.verify_admin_csrf(&headers).await {
        return auth_err(code);
    }
    state.revoke_admin_session(&headers).await;
    state
        .engine
        .push_log("info", "security", "Admin logged out")
        .await;
    let mut resp_headers = HeaderMap::new();
    resp_headers.insert(
        SET_COOKIE,
        HeaderValue::from_static(
            "tws_admin_session=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0",
        ),
    );
    (
        StatusCode::OK,
        resp_headers,
        Json(serde_json::json!({ "ok": true })),
    )
        .into_response()
}

pub async fn revoke_all_sessions(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(code) = state.verify_admin_csrf(&headers).await {
        return auth_err(code);
    }
    let revoked = state.revoke_all_admin_sessions().await;
    state
        .engine
        .push_log(
            "warn",
            "security",
            format!("Revoked all admin sessions ({revoked})"),
        )
        .await;
    let mut resp_headers = HeaderMap::new();
    resp_headers.insert(
        SET_COOKIE,
        HeaderValue::from_static(
            "tws_admin_session=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0",
        ),
    );
    (
        StatusCode::OK,
        resp_headers,
        Json(serde_json::json!({ "ok": true, "revoked": revoked })),
    )
        .into_response()
}

pub async fn me(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let Some(sess) = state.verify_admin_session(&headers).await else {
        return unauthorized();
    };
    Json(serde_json::json!({
        "authenticated": true,
        "username": state.config.admin_user,
        "csrfToken": sess.csrf_token,
    }))
    .into_response()
}

pub async fn overview(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if state.verify_admin_session(&headers).await.is_none() {
        return unauthorized();
    }
    let trackers = state.store.trackers().await;
    let security = evaluate_security_posture(
        &state.config,
        &trackers,
        state.active_sessions_count().await,
        state.is_https_request(&headers),
    );
    let mut views = Vec::with_capacity(trackers.len());
    for t in trackers {
        views.push(to_public_view(&state, t).await);
    }
    let api_keys = state.store.list_api_keys_public().await;
    let base_url = state.resolve_base_url(&headers);
    let (cache_hits, cache_misses) = state.engine.cache_stats();
    let history = state.history.stats_async().await;
    let feed = state.feed.status().await;
    let autotest = state.autotest.status().await;
    let webhooks = state.store.list_webhooks_public().await;
    let webhook_outbox = state.history.webhook_outbox_stats_async().await;

    Json(serde_json::json!({
        "app": "OpenStream TWS",
        "version": env!("CARGO_PKG_VERSION"),
        "startedAt": state.engine.started_at(),
        "baseUrl": base_url,
        "cacheEntries": state.engine.cache_entry_count(),
        "cacheHits": cache_hits,
        "cacheMisses": cache_misses,
        "cacheTtlSecs": state.config.cache_ttl_secs,
        "history": history,
        "feed": feed,
        "autoTest": autotest,
        "webhooksCount": webhooks.len(),
        "webhookOutbox": webhook_outbox,
        "trackers": views,
        "apiKeysCount": api_keys.len(),
        "defaultApiKeyMask": state.store.first_api_key_prefix().await,
        "security": security,
    }))
    .into_response()
}

pub async fn list_trackers(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if state.verify_admin_session(&headers).await.is_none() {
        return unauthorized();
    }
    let trackers = state.store.trackers().await;
    let mut views = Vec::with_capacity(trackers.len());
    for t in trackers {
        views.push(to_public_view(&state, t).await);
    }
    Json(views).into_response()
}

pub async fn update_tracker(
    State(state): State<AppState>,
    Path(id): Path<u32>,
    headers: HeaderMap,
    Json(body): Json<UpdateTrackerBody>,
) -> Response {
    if let Err(code) = state.verify_admin_csrf(&headers).await {
        return auth_err(code);
    }

    // Валидация зеркал и прокси до сохранения (защита от SSRF)
    let validated_mirrors = if let Some(mirrors) = body.mirrors {
        let mut out = Vec::new();
        for m in mirrors {
            let trimmed = m.trim();
            if trimmed.is_empty() {
                continue;
            }
            match validate_mirror_url(trimmed) {
                Ok(clean) => out.push(clean),
                Err(err) => {
                    return (
                        StatusCode::BAD_REQUEST,
                        Json(serde_json::json!({ "error": err.to_string() })),
                    )
                        .into_response();
                }
            }
        }
        Some(out)
    } else {
        None
    };

    let validated_proxy = if let Some(proxy) = body.proxy_url.filter(|v| v != "••••••••")
    {
        let trimmed = proxy.trim();
        if trimmed.is_empty() {
            Some(None)
        } else {
            match validate_proxy_url(trimmed) {
                Ok(clean) => Some(Some(clean)),
                Err(err) => {
                    return (
                        StatusCode::BAD_REQUEST,
                        Json(serde_json::json!({ "error": err.to_string() })),
                    )
                        .into_response();
                }
            }
        }
    } else {
        None
    };

    if body.clear_external_gateway_token != Some(true)
        && body
            .external_gateway_token
            .as_deref()
            .is_some_and(|tok| tok.trim().chars().any(char::is_control))
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error":"Некорректный токен шлюза"})),
        )
            .into_response();
    }
    let validated_gateway = if let Some(gw) = body.external_gateway_url {
        let trimmed = gw.trim();
        if trimmed.is_empty() {
            Some(None)
        } else {
            match state.store.gateway_policy.authorize(trimmed) {
                Ok(clean) => Some(Some(clean)),
                Err(err) => {
                    return (
                        StatusCode::BAD_REQUEST,
                        Json(serde_json::json!({ "error": err.to_string() })),
                    )
                        .into_response();
                }
            }
        }
    } else {
        None
    };

    let updated = state
        .store
        .update_tracker(id, |t, secret_box| {
            if let Some(enabled) = body.enabled {
                t.enabled = enabled;
            }
            if let Some(cleaned) = validated_mirrors
                && !cleaned.is_empty()
            {
                anyhow::ensure!(
                    t.mirrors.first() == cleaned.first() || !t.has_credentials(),
                    "Сначала очистите реквизиты прежнего зеркала"
                );
                t.mirrors = cleaned;
            }
            if let Some(proxy_opt) = validated_proxy {
                t.proxy_url = proxy_opt;
            }
            if let Some(gw_opt) = validated_gateway {
                let previous = t
                    .external_gateway_url
                    .as_deref()
                    .and_then(|url| crate::security::validate_gateway_url(url).ok());
                if gw_opt.is_none() || previous != gw_opt {
                    t.external_gateway_token_enc = None;
                }
                t.external_gateway_url = gw_opt;
            }
            if body.clear_external_gateway_token == Some(true) {
                t.external_gateway_token_enc = None;
            } else if let Some(tok) = body.external_gateway_token.filter(|s| !s.trim().is_empty()) {
                anyhow::ensure!(
                    t.external_gateway_url.as_deref().is_some_and(|url| state
                        .store
                        .gateway_policy
                        .authorize(url)
                        .is_ok()),
                    "Сначала укажите разрешённый шлюз"
                );
                t.external_gateway_token_enc = Some(secret_box.encrypt(tok.trim())?);
            }
            if let Some(allow_insecure) = body.allow_insecure_tls {
                t.allow_insecure_tls = allow_insecure;
            }
            if let Some(timeout) = body.timeout_secs {
                t.timeout_secs = timeout.clamp(3, 60);
            }
            if let Some(rpm) = body.rate_limit_per_min {
                t.rate_limit_per_min = rpm.clamp(5, 300);
            }
            if body.clear_feed_interval == Some(true) {
                t.feed_interval_secs = None;
            } else if let Some(fi) = body.feed_interval_secs {
                t.feed_interval_secs = if fi == 0 {
                    None
                } else {
                    Some(fi.clamp(60, 86_400))
                };
            }
            let account_changed = body
                .username
                .as_ref()
                .is_some_and(|user| user.trim() != t.username.as_deref().unwrap_or_default());
            if account_changed {
                t.password_enc = None;
            }
            if account_changed
                || body.clear_password == Some(true)
                || body.password.as_ref().is_some_and(|p| !p.is_empty())
                || body.cookie.as_ref().is_some_and(|v| !v.trim().is_empty())
            {
                t.cookie_enc = None;
                t.session_cookie_enc = None;
                t.session_user_agent = None;
                t.session_updated_at = None;
            }
            if let Some(user) = body.username {
                let trimmed = user.trim();
                t.username = if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_string())
                };
            }
            if body.clear_password == Some(true) {
                t.password_enc = None;
            } else if let Some(pass) = body.password.filter(|s| !s.is_empty()) {
                t.password_enc = Some(secret_box.encrypt(&pass)?);
            }
            if body.clear_cookie == Some(true) {
                t.cookie_enc = None;
                t.session_cookie_enc = None;
                t.session_user_agent = None;
                t.session_updated_at = None;
            } else if let Some(raw_cookie) = body.cookie.filter(|s| !s.trim().is_empty()) {
                // Мастер импорта cookie: понимает cURL, JSON-массив, заголовок Cookie: и чистую строку
                let normalized = normalize_imported_cookie(&raw_cookie)
                    .unwrap_or_else(|| raw_cookie.trim().to_string());
                t.cookie_enc = Some(secret_box.encrypt(&normalized)?);
            }
            Ok(())
        })
        .await;

    match updated {
        Err(err) if err.to_string().starts_with("Сначала") => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error":err.to_string()})),
        )
            .into_response(),
        Ok(Some(tracker)) => {
            state.engine.evict_client(id).await;
            state.engine.reset_circuit(id).await;
            state.engine.invalidate_cache().await;
            state
                .engine
                .push_log(
                    "info",
                    &tracker.slug,
                    "Tracker settings updated (search cache invalidated)",
                )
                .await;
            Json(to_public_view(&state, tracker).await).into_response()
        }
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Tracker not found" })),
        )
            .into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

pub async fn test_tracker(
    State(state): State<AppState>,
    Path(id): Path<u32>,
    headers: HeaderMap,
) -> Response {
    if let Err(code) = state.verify_admin_csrf(&headers).await {
        return auth_err(code);
    }
    state.engine.reset_circuit(id).await;
    let outcome = state
        .engine
        .search(SearchRequest {
            query: "2026".to_string(),
            imdb_id: None,
            categories: Vec::new(),
            indexer_ids: Some(vec![id]),
            include_disabled: true,
            ignore_cooldown: true,
            limit: 10,
            bypass_cache: true,
        })
        .await;
    let diag = outcome.diagnostics.into_iter().next();
    Json(serde_json::json!({
        "ok": diag.as_ref().map(|d| d.ok).unwrap_or(false),
        "diagnostic": diag,
        "sampleCount": outcome.releases.len(),
    }))
    .into_response()
}

pub async fn relogin_tracker(
    State(state): State<AppState>,
    Path(id): Path<u32>,
    headers: HeaderMap,
) -> Response {
    if let Err(code) = state.verify_admin_csrf(&headers).await {
        return auth_err(code);
    }
    match state.engine.relogin_tracker(id).await {
        Ok(mirror) => {
            state.engine.invalidate_cache().await;
            Json(serde_json::json!({ "ok": true, "mirror": mirror })).into_response()
        }
        Err(err) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "ok": false, "error": err.to_string() })),
        )
            .into_response(),
    }
}

pub async fn reset_tracker(
    State(state): State<AppState>,
    Path(id): Path<u32>,
    headers: HeaderMap,
) -> Response {
    if let Err(code) = state.verify_admin_csrf(&headers).await {
        return auth_err(code);
    }
    let Some(tracker) = state.store.get_tracker_by_id(id).await else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Tracker not found" })),
        )
            .into_response();
    };
    state.engine.reset_circuit(id).await;
    state
        .engine
        .push_log("info", &tracker.slug, "Tracker cooldown reset manually")
        .await;
    Json(to_public_view(&state, tracker).await).into_response()
}

pub async fn debug_search(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<TwsFilterParams>,
) -> Response {
    if state.verify_admin_session(&headers).await.is_none() {
        return unauthorized();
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
            limit: 0,
            bypass_cache: params.bypass_cache.unwrap_or(false),
        })
        .await;

    let total_before_filter = outcome.releases.len();
    let base_url = state.resolve_base_url(&headers);
    let releases = filter_and_enrich(outcome.releases, &params, &base_url);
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

pub async fn list_api_keys(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if state.verify_admin_session(&headers).await.is_none() {
        return unauthorized();
    }
    Json(state.store.list_api_keys_public().await).into_response()
}

pub async fn create_api_key(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CreateApiKeyBody>,
) -> Response {
    if let Err(code) = state.verify_admin_csrf(&headers).await {
        return auth_err(code);
    }
    if body
        .scopes
        .as_ref()
        .is_some_and(|s| !crate::storage::StateStore::valid_scopes(s))
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error":"Некорректные права ключа"})),
        )
            .into_response();
    }
    match state.store.create_api_key(body.name, body.scopes).await {
        Ok((view, plain_key)) => {
            state
                .engine
                .push_log(
                    "info",
                    "security",
                    format!("API key created: {} ({})", view.name, view.key_prefix),
                )
                .await;
            (
                StatusCode::CREATED,
                Json(serde_json::json!({
                    "record": view,
                    "key": plain_key,
                })),
            )
                .into_response()
        }
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

pub async fn reveal_api_key(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    if let Err(code) = state.verify_admin_csrf(&headers).await {
        return auth_err(code);
    }
    match state.store.reveal_api_key(&id).await {
        Some(key) => {
            state
                .engine
                .push_log("warn", "security", format!("API key revealed (id={id})"))
                .await;
            Json(serde_json::json!({ "id": id, "key": key })).into_response()
        }
        None => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "API key not found" })),
        )
            .into_response(),
    }
}

pub async fn delete_api_key(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    if let Err(code) = state.verify_admin_csrf(&headers).await {
        return auth_err(code);
    }
    match state.store.delete_api_key(&id).await {
        Ok(true) => {
            state
                .engine
                .push_log("warn", "security", format!("API key deleted (id={id})"))
                .await;
            Json(serde_json::json!({ "ok": true })).into_response()
        }
        Ok(false) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "API key not found" })),
        )
            .into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

pub async fn clear_cache(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(code) = state.verify_admin_csrf(&headers).await {
        return auth_err(code);
    }
    state.engine.clear_cache().await;
    Json(serde_json::json!({ "ok": true })).into_response()
}

pub async fn recent_logs(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<LogsQuery>,
) -> Response {
    if state.verify_admin_session(&headers).await.is_none() {
        return unauthorized();
    }
    Json(state.engine.recent_logs(q.limit.unwrap_or(100)).await).into_response()
}

/// `POST /api/admin/trackers/{id}/diagnose` — расширенная диагностика 403/TLS/CAPTCHA/сессии.
pub async fn diagnose_tracker(
    State(state): State<AppState>,
    Path(id): Path<u32>,
    headers: HeaderMap,
) -> Response {
    if let Err(code) = state.verify_admin_csrf(&headers).await {
        return auth_err(code);
    }
    match state.engine.diagnose_tracker(id).await {
        Ok(report) => Json(report).into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

/// `POST /api/admin/feed/run` — принудительный запуск цикла Tracker Feed Engine.
pub async fn run_feed_now(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(code) = state.verify_admin_csrf(&headers).await {
        return auth_err(code);
    }
    let status = state.feed.run_once().await;
    Json(status).into_response()
}

/// `GET /api/admin/autotest` — текущие настройки, статус и история автотеста трекеров.
pub async fn get_autotest(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if state.verify_admin_session(&headers).await.is_none() {
        return unauthorized();
    }
    Json(state.autotest.status().await).into_response()
}

/// `PATCH /api/admin/autotest` — обновление настроек автотеста трекеров (сохраняется в `state.json`).
pub async fn update_autotest(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<UpdateAutoTestBody>,
) -> Response {
    if let Err(code) = state.verify_admin_csrf(&headers).await {
        return auth_err(code);
    }
    let current = state.autotest.status().await.config;
    let next = AutoTestConfig {
        enabled: body.enabled.unwrap_or(current.enabled),
        interval_mins: body.interval_mins.unwrap_or(current.interval_mins),
        mode: body.mode.unwrap_or(current.mode),
        test_query: body.test_query.unwrap_or(current.test_query),
        include_disabled: body.include_disabled.unwrap_or(current.include_disabled),
        auto_relogin_on_expired: body
            .auto_relogin_on_expired
            .unwrap_or(current.auto_relogin_on_expired),
        auto_disable_after_failures: body
            .auto_disable_after_failures
            .unwrap_or(current.auto_disable_after_failures),
        tracker_ids: body.tracker_ids.unwrap_or(current.tracker_ids),
    };
    match state.autotest.update_config(next).await {
        Ok(status) => Json(status).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

/// `POST /api/admin/autotest/run` — немедленный ручной запуск автотеста трекеров.
pub async fn run_autotest_now(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Option<Json<RunAutoTestBody>>,
) -> Response {
    if let Err(code) = state.verify_admin_csrf(&headers).await {
        return auth_err(code);
    }
    let ignore_cooldown = body.map(|b| b.0.ignore_cooldown).unwrap_or(true);
    let status = state.autotest.run_now(ignore_cooldown).await;
    Json(status).into_response()
}

pub async fn list_webhooks(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if state.verify_admin_session(&headers).await.is_none() {
        return unauthorized();
    }
    Json(state.store.list_webhooks_public().await).into_response()
}

pub async fn create_webhook(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CreateWebhookBody>,
) -> Response {
    if let Err(code) = state.verify_admin_csrf(&headers).await {
        return auth_err(code);
    }
    let clean_url = match validate_mirror_url(&body.url) {
        Ok(u) => u,
        Err(err) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": err.to_string() })),
            )
                .into_response();
        }
    };
    match state
        .store
        .create_webhook(
            body.name,
            clean_url,
            body.events,
            body.query_filter,
            body.secret,
        )
        .await
    {
        Ok(view) => {
            state
                .engine
                .push_log(
                    "info",
                    "webhooks",
                    format!("Webhook created: {}", view.name),
                )
                .await;
            (StatusCode::CREATED, Json(view)).into_response()
        }
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

pub async fn toggle_webhook(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<ToggleWebhookBody>,
) -> Response {
    if let Err(code) = state.verify_admin_csrf(&headers).await {
        return auth_err(code);
    }
    match state.store.toggle_webhook(&id, body.enabled).await {
        Ok(Some(view)) => Json(view).into_response(),
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Webhook not found" })),
        )
            .into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

pub async fn delete_webhook(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    if let Err(code) = state.verify_admin_csrf(&headers).await {
        return auth_err(code);
    }
    match state.store.delete_webhook(&id).await {
        Ok(true) => {
            state
                .engine
                .push_log("warn", "webhooks", format!("Webhook deleted (id={id})"))
                .await;
            Json(serde_json::json!({ "ok": true })).into_response()
        }
        Ok(false) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Webhook not found" })),
        )
            .into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

pub async fn test_webhook(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    if let Err(code) = state.verify_admin_csrf(&headers).await {
        return auth_err(code);
    }
    match state.webhooks.send_test(&id).await {
        Ok(code) => Json(serde_json::json!({ "ok": true, "status": code })).into_response(),
        Err(err) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "ok": false, "error": err.to_string() })),
        )
            .into_response(),
    }
}

/// `GET /api/admin/webhooks/deliveries` — очередь SQLite Transactional Outbox и dead-letter.
pub async fn list_webhook_deliveries(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    if state.verify_admin_session(&headers).await.is_none() {
        return unauthorized();
    }
    let stats = state.history.webhook_outbox_stats_async().await;
    match state.history.list_webhook_deliveries_async(50).await {
        Ok(deliveries) => Json(serde_json::json!({
            "stats": stats,
            "deliveries": deliveries,
        }))
        .into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

/// `POST /api/admin/webhooks/deliveries/{id}/retry` — ручной повтор доставки из dead_letter / очереди.
pub async fn retry_webhook_delivery(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Response {
    if let Err(code) = state.verify_admin_csrf(&headers).await {
        return auth_err(code);
    }
    match state.history.retry_webhook_delivery_async(id).await {
        Ok(true) => {
            state.webhooks.wake();
            Json(serde_json::json!({ "ok": true, "id": id })).into_response()
        }
        Ok(false) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Webhook delivery not found" })),
        )
            .into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

pub async fn list_adapter_catalog(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if state.verify_admin_session(&headers).await.is_none() {
        return unauthorized();
    }
    Json(serde_json::json!({ "templates": catalog_templates() })).into_response()
}

pub async fn list_declarative_adapters(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    if state.verify_admin_session(&headers).await.is_none() {
        return unauthorized();
    }
    Json(serde_json::json!({ "adapters": state.engine.list_declarative_specs() })).into_response()
}

pub async fn save_declarative_adapter(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<SaveAdapterBody>,
) -> Response {
    if let Err(code) = state.verify_admin_csrf(&headers).await {
        return auth_err(code);
    }
    let (spec, cfg) = match save_declarative_yaml(&state.config.data_dir, &body.yaml) {
        Ok(v) => v,
        Err(err) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": err.to_string() })),
            )
                .into_response();
        }
    };
    if let Err(err) = state.store.upsert_declarative_tracker(cfg).await {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": err.to_string() })),
        )
            .into_response();
    }
    let reloaded = load_declarative_specs(&state.config.data_dir);
    let count = state.engine.reload_declarative_specs(reloaded);
    state.engine.invalidate_cache().await;
    state
        .engine
        .push_log(
            "info",
            "adapters",
            format!(
                "Declarative YAML adapter saved & hot-reloaded: {}",
                spec.slug
            ),
        )
        .await;
    (
        StatusCode::CREATED,
        Json(serde_json::json!({ "ok": true, "slug": spec.slug, "loadedCount": count })),
    )
        .into_response()
}

pub async fn delete_declarative_adapter(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    headers: HeaderMap,
) -> Response {
    if let Err(code) = state.verify_admin_csrf(&headers).await {
        return auth_err(code);
    }
    match delete_declarative_yaml(&state.config.data_dir, &slug) {
        Ok(true) => {
            let _ = state.store.remove_tracker_by_slug(&slug).await;
            let reloaded = load_declarative_specs(&state.config.data_dir);
            let count = state.engine.reload_declarative_specs(reloaded);
            state.engine.invalidate_cache().await;
            state
                .engine
                .push_log(
                    "warn",
                    "adapters",
                    format!("Declarative YAML adapter removed: {slug}"),
                )
                .await;
            Json(serde_json::json!({ "ok": true, "loadedCount": count })).into_response()
        }
        Ok(false) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Declarative adapter not found" })),
        )
            .into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

pub async fn reload_declarative_adapters(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    if let Err(code) = state.verify_admin_csrf(&headers).await {
        return auth_err(code);
    }
    let specs = load_declarative_specs(&state.config.data_dir);
    for spec in specs.values() {
        if let Ok(cfg) = spec.to_tracker_config() {
            let _ = state.store.upsert_declarative_tracker(cfg).await;
        }
    }
    let count = state.engine.reload_declarative_specs(specs);
    state.engine.invalidate_cache().await;
    state
        .engine
        .push_log(
            "info",
            "adapters",
            format!("Hot-reloaded declarative YAML adapters ({count})"),
        )
        .await;
    Json(serde_json::json!({ "ok": true, "loadedCount": count })).into_response()
}
