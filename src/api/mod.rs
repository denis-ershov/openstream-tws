pub mod admin;
pub mod mcp;
pub mod metrics;
pub mod openapi;
pub mod prowlarr;
pub mod torznab;
pub mod tws;
pub mod ui;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware;
use axum::response::IntoResponse;
use axum::routing::{delete, get, patch, post};
use axum::{Json, Router};
use tokio::sync::RwLock;
use tower_http::compression::CompressionLayer;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::trace::TraceLayer;

use crate::autotest::TrackerAutoTester;
use crate::config::AppConfig;
use crate::crypto::{constant_time_eq, generate_token};
use crate::engine::SearchEngine;
use crate::feed::TrackerFeedEngine;
use crate::history::ReleaseHistoryStore;
use crate::security::{LoginRateLimiter, security_headers_middleware};
use crate::storage::StateStore;
use crate::webhooks::WebhookDispatcher;

pub const ADMIN_SESSION_COOKIE: &str = "tws_admin_session";
const SESSION_TTL: Duration = Duration::from_secs(7 * 24 * 60 * 60);

#[derive(Debug, Clone)]
pub struct AdminSession {
    pub expires_at: Instant,
    pub csrf_token: String,
    #[allow(dead_code)]
    pub ip: String,
}

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<AppConfig>,
    pub store: Arc<StateStore>,
    pub history: Arc<ReleaseHistoryStore>,
    pub engine: Arc<SearchEngine>,
    pub feed: Arc<TrackerFeedEngine>,
    pub autotest: Arc<TrackerAutoTester>,
    pub webhooks: Arc<WebhookDispatcher>,
    pub admin_sessions: Arc<RwLock<HashMap<String, AdminSession>>>,
    pub login_limiter: Arc<LoginRateLimiter>,
}

impl AppState {
    pub async fn create_admin_session(&self, ip: String) -> (String, String) {
        let token = generate_token(32);
        let csrf_token = generate_token(24);
        let expires_at = Instant::now() + SESSION_TTL;
        let mut map = self.admin_sessions.write().await;
        let now = Instant::now();
        map.retain(|_, s| s.expires_at > now);
        map.insert(
            token.clone(),
            AdminSession {
                expires_at,
                csrf_token: csrf_token.clone(),
                ip,
            },
        );
        (token, csrf_token)
    }

    pub async fn verify_admin_session(&self, headers: &HeaderMap) -> Option<AdminSession> {
        let cookie_hdr = headers.get(axum::http::header::COOKIE)?.to_str().ok()?;
        let token = cookie_hdr
            .split(';')
            .map(str::trim)
            .find_map(|part| part.strip_prefix(&format!("{ADMIN_SESSION_COOKIE}=")))?;
        let map = self.admin_sessions.read().await;
        let sess = map.get(token)?;
        if sess.expires_at > Instant::now() {
            Some(sess.clone())
        } else {
            None
        }
    }

    /// Проверяет сессию администратора + CSRF-токен (`X-CSRF-Token`) для мутирующих запросов.
    pub async fn verify_admin_csrf(&self, headers: &HeaderMap) -> Result<AdminSession, StatusCode> {
        let Some(sess) = self.verify_admin_session(headers).await else {
            return Err(StatusCode::UNAUTHORIZED);
        };
        let Some(csrf_hdr) = headers.get("x-csrf-token").and_then(|v| v.to_str().ok()) else {
            return Err(StatusCode::FORBIDDEN);
        };
        if !constant_time_eq(csrf_hdr.trim(), &sess.csrf_token) {
            return Err(StatusCode::FORBIDDEN);
        }
        Ok(sess)
    }

    pub async fn active_sessions_count(&self) -> usize {
        let now = Instant::now();
        self.admin_sessions
            .read()
            .await
            .values()
            .filter(|s| s.expires_at > now)
            .count()
    }

    pub async fn revoke_admin_session(&self, headers: &HeaderMap) {
        let Some(cookie_hdr) = headers
            .get(axum::http::header::COOKIE)
            .and_then(|v| v.to_str().ok())
        else {
            return;
        };
        if let Some(token) = cookie_hdr
            .split(';')
            .map(str::trim)
            .find_map(|part| part.strip_prefix(&format!("{ADMIN_SESSION_COOKIE}=")))
        {
            self.admin_sessions.write().await.remove(token);
        }
    }

    pub async fn revoke_all_admin_sessions(&self) -> usize {
        let mut map = self.admin_sessions.write().await;
        let count = map.len();
        map.clear();
        count
    }

    pub async fn verify_api_auth(&self, headers: &HeaderMap, query_apikey: Option<&str>) -> bool {
        self.verify_api_auth_scoped(headers, query_apikey, None)
            .await
    }

    pub async fn verify_api_auth_scoped(
        &self,
        headers: &HeaderMap,
        query_apikey: Option<&str>,
        required_scope: Option<&str>,
    ) -> bool {
        let Some(key) = Self::api_candidate(headers, query_apikey) else {
            return false;
        };
        self.store
            .verify_api_key_with_scope(key, required_scope)
            .await
    }

    fn api_candidate<'a>(headers: &'a HeaderMap, query: Option<&'a str>) -> Option<&'a str> {
        headers
            .get("x-api-key")
            .map(|v| v.to_str().unwrap_or_default())
            .or(query)
            .map(str::trim)
    }

    async fn compatibility_link(
        &self,
        headers: &HeaderMap,
        query: Option<&str>,
        tracker: u32,
        target: &str,
    ) -> (String, Option<String>) {
        if target.starts_with("magnet:") {
            return (target.to_owned(), None);
        }
        let candidate = Self::api_candidate(headers, query).unwrap_or_default();
        let link = format!(
            "{}/{tracker}/download?guid={}",
            self.resolve_base_url(headers),
            urlencoding::encode(target)
        );
        let grant = self.store.download_grant(candidate, tracker, target).await;
        (link, grant)
    }

    pub fn is_https_request(&self, _headers: &HeaderMap) -> bool {
        self.config.cookie_secure
            || self
                .config
                .public_url
                .as_deref()
                .is_some_and(|u| u.starts_with("https://"))
    }

    pub fn resolve_base_url(&self, _headers: &HeaderMap) -> String {
        self.config
            .public_url
            .clone()
            .unwrap_or_else(|| format!("http://localhost:{}", self.config.port))
    }
}

pub fn build_router(state: AppState) -> Router {
    let cors_layer = if state.config.cors_origins.is_empty() {
        // По умолчанию строгий same-origin (без Access-Control-Allow-Origin: *)
        CorsLayer::new()
    } else {
        let origins: Vec<HeaderValue> = state
            .config
            .cors_origins
            .iter()
            .filter_map(|o| HeaderValue::from_str(o).ok())
            .collect();
        CorsLayer::new()
            .allow_origin(AllowOrigin::list(origins))
            .allow_methods([Method::GET, Method::POST, Method::PATCH, Method::DELETE])
            .allow_headers([
                axum::http::header::CONTENT_TYPE,
                axum::http::header::HeaderName::from_static("x-api-key"),
                axum::http::header::HeaderName::from_static("x-csrf-token"),
                axum::http::header::HeaderName::from_static("x-tws-download-grant"),
            ])
    };

    Router::new()
        // Health, ping & metrics
        .route("/ping", get(ping))
        .route("/healthz", get(healthz))
        .route("/metrics", get(metrics::prometheus_metrics))
        // Prowlarr-compatible API (drop-in for AniSync)
        .route("/api/v1/system/status", get(prowlarr::system_status))
        .route("/api/v1/search", get(prowlarr::search))
        .route("/{indexer_id}/download", get(prowlarr::download))
        // OpenStream TWS Native API v1 (метаданные, SSE-стрим, история изменений, RSS, OpenAPI)
        .route("/api/tws/v1/search", get(tws::search_v1))
        .route("/api/tws/v1/search/stream", get(tws::search_stream_v1))
        .route("/api/tws/v1/trackers", get(tws::list_trackers_v1))
        .route("/api/tws/v1/parse", get(tws::parse_title_v1))
        .route("/api/tws/v1/changes", get(tws::changes_v1))
        .route("/api/tws/v1/recent", get(tws::recent_v1))
        .route("/api/tws/v1/rss", get(tws::rss_v1))
        .route("/api/tws/v1/openapi.json", get(openapi::openapi_spec))
        // Model Context Protocol (MCP) JSON-RPC 2.0 server for AI agents
        .route("/mcp", get(mcp::mcp_info).post(mcp::handle_mcp))
        // Torznab XML API (for Sonarr / Radarr / Bazarr / qBittorrent)
        .route("/torznab/all/api", get(torznab::torznab_all))
        .route("/torznab/{indexer_id}/api", get(torznab::torznab_single))
        // Admin Auth
        .route("/api/admin/login", post(admin::login))
        .route("/api/admin/logout", post(admin::logout))
        .route("/api/admin/me", get(admin::me))
        .route(
            "/api/admin/sessions/revoke-all",
            post(admin::revoke_all_sessions),
        )
        // Admin Management API
        .route("/api/admin/overview", get(admin::overview))
        .route("/api/admin/trackers", get(admin::list_trackers))
        .route("/api/admin/trackers/{id}", patch(admin::update_tracker))
        .route("/api/admin/trackers/{id}/test", post(admin::test_tracker))
        .route("/api/admin/trackers/{id}/relogin", post(admin::relogin_tracker))
        .route("/api/admin/trackers/{id}/reset", post(admin::reset_tracker))
        .route("/api/admin/trackers/{id}/diagnose", post(admin::diagnose_tracker))
        .route("/api/admin/feed/run", post(admin::run_feed_now))
        .route(
            "/api/admin/autotest",
            get(admin::get_autotest).patch(admin::update_autotest),
        )
        .route("/api/admin/autotest/run", post(admin::run_autotest_now))
        .route(
            "/api/admin/webhooks",
            get(admin::list_webhooks).post(admin::create_webhook),
        )
        .route(
            "/api/admin/webhooks/{id}",
            patch(admin::toggle_webhook).delete(admin::delete_webhook),
        )
        .route("/api/admin/webhooks/{id}/test", post(admin::test_webhook))
        .route(
            "/api/admin/webhooks/deliveries",
            get(admin::list_webhook_deliveries),
        )
        .route(
            "/api/admin/webhooks/deliveries/{id}/retry",
            post(admin::retry_webhook_delivery),
        )
        .route("/api/admin/adapters/catalog", get(admin::list_adapter_catalog))
        .route(
            "/api/admin/adapters",
            get(admin::list_declarative_adapters).post(admin::save_declarative_adapter),
        )
        .route(
            "/api/admin/adapters/{slug}",
            delete(admin::delete_declarative_adapter),
        )
        .route(
            "/api/admin/adapters/reload",
            post(admin::reload_declarative_adapters),
        )
        .route("/api/admin/search", get(admin::debug_search))
        .route(
            "/api/admin/api-keys",
            get(admin::list_api_keys).post(admin::create_api_key),
        )
        .route("/api/admin/api-keys/{id}", delete(admin::delete_api_key))
        .route(
            "/api/admin/api-keys/{id}/reveal",
            post(admin::reveal_api_key),
        )
        .route("/api/admin/cache/clear", post(admin::clear_cache))
        .route("/api/admin/logs", get(admin::recent_logs))
        // Embedded Admin UI
        .route("/", get(ui::index))
        .fallback(ui::fallback_asset)
        .layer(middleware::from_fn(security_headers_middleware))
        .layer(RequestBodyLimitLayer::new(1024 * 1024))
        .layer(CompressionLayer::new())
        .layer(cors_layer)
        .layer(TraceLayer::new_for_http().make_span_with(|req: &axum::http::Request<axum::body::Body>| tracing::info_span!("http",method=%req.method(),path=req.uri().path())))
        .with_state(state)
}

async fn ping() -> impl IntoResponse {
    (StatusCode::OK, Json(serde_json::json!({ "status": "OK" })))
}

async fn healthz(State(state): State<AppState>) -> impl IntoResponse {
    let trackers = state.store.trackers().await;
    let enabled = trackers.iter().filter(|t| t.enabled).count();
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "status": "ok",
            "app": "OpenStream TWS",
            "version": env!("CARGO_PKG_VERSION"),
            "trackersTotal": trackers.len(),
            "trackersEnabled": enabled,
            "cacheEntries": state.engine.cache_entry_count(),
            "startedAt": state.engine.started_at(),
        })),
    )
}
