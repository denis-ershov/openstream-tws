use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tokio::sync::RwLock;
use tower::ServiceExt;

use openstream_tws::api::{build_router, AppState};
use openstream_tws::autotest::TrackerAutoTester;
use openstream_tws::config::AppConfig;
use openstream_tws::engine::SearchEngine;
use openstream_tws::feed::TrackerFeedEngine;
use openstream_tws::history::ReleaseHistoryStore;
use openstream_tws::models::AutoTestConfig;
use openstream_tws::security::LoginRateLimiter;
use openstream_tws::storage::StateStore;
use openstream_tws::webhooks::WebhookDispatcher;

const TEST_API_KEY: &str = "tws_integration_test_key_v100";

fn build_test_app() -> (axum::Router, PathBuf) {
    let dir = std::env::temp_dir().join(format!("tws_int_{}", uuid::Uuid::new_v4()));
    let config = Arc::new(AppConfig {
        host: "127.0.0.1".to_string(),
        port: 9117,
        data_dir: dir.clone(),
        log_level: "warn".to_string(),
        public_url: Some("https://tws.test".to_string()),
        admin_user: "admin".to_string(),
        admin_password: "IntegrationPassword2026!".to_string(),
        master_key: "0123456789abcdef0123456789abcdef".to_string(),
        master_key_is_default: false,
        initial_api_key: Some(TEST_API_KEY.to_string()),
        cache_ttl_secs: 180,
        cache_max_bytes: 16 * 1024 * 1024,
        default_timeout_secs: 5,
        search_deadline_ms: 5_000,
        search_max_concurrency: 4,
        feed_interval_secs: 0,
        autotest_enabled: false,
        autotest_interval_mins: 30,
        autotest_query: "2026".to_string(),
        cookie_secure: false,
        trust_proxy: false,
        trusted_proxies: Vec::new(),
        production_mode: false,
        allow_insecure_defaults: false,
        cors_origins: Vec::new(),
    });

    let store = Arc::new(
        StateStore::load_or_init(
            &dir,
            &config.master_key,
            config.initial_api_key.clone(),
            config.default_timeout_secs,
            Vec::new(),
        )
        .unwrap(),
    );
    let history = Arc::new(ReleaseHistoryStore::open(&dir).unwrap());
    let webhooks = WebhookDispatcher::spawn(Arc::clone(&store), Arc::clone(&history));
    let engine = Arc::new(SearchEngine::new(
        Arc::clone(&store),
        Arc::clone(&history),
        Some(Arc::clone(&webhooks)),
        HashMap::new(),
        config.cache_ttl_secs,
        config.cache_max_bytes,
        config.search_deadline_ms,
        config.search_max_concurrency,
    ));
    let feed = TrackerFeedEngine::spawn(
        Arc::clone(&engine),
        Arc::clone(&store),
        Arc::clone(&history),
        Arc::clone(&webhooks),
        0,
    );
    let autotest = TrackerAutoTester::spawn(
        Arc::clone(&engine),
        Arc::clone(&store),
        AutoTestConfig {
            enabled: false,
            ..Default::default()
        },
    );

    let state = AppState {
        config,
        store,
        history,
        engine,
        feed,
        autotest,
        webhooks,
        admin_sessions: Arc::new(RwLock::new(HashMap::new())),
        login_limiter: Arc::new(LoginRateLimiter::new()),
    };
    (build_router(state), dir)
}

async fn body_json(resp: axum::response::Response) -> Value {
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

#[tokio::test]
async fn integration_public_native_prowlarr_torznab_metrics_and_mcp() {
    let (app, dir) = build_test_app();

    // 1. /ping & /healthz & /api/tws/v1/openapi.json
    let resp = app
        .clone()
        .oneshot(Request::builder().uri("/healthz").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let hz = body_json(resp).await;
    assert_eq!(hz["version"], "1.1.2");
    assert_eq!(hz["trackersTotal"], 8);

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/tws/v1/openapi.json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let oa = body_json(resp).await;
    assert_eq!(oa["openapi"], "3.1.0");

    // 2. Auth enforcement (401 without key, 200 with key)
    let unauth = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/tws/v1/trackers")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    let ok_tr = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/tws/v1/trackers")
                .header("x-api-key", TEST_API_KEY)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_tr.status(), StatusCode::OK);
    let tr_json = body_json(ok_tr).await;
    assert_eq!(tr_json["trackers"].as_array().unwrap().len(), 8);

    // 3. Unknown tracker slug -> 400 Bad Request
    let bad_slug = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/tws/v1/search?q=test&trackers=unknown_slug")
                .header("x-api-key", TEST_API_KEY)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_slug.status(), StatusCode::BAD_REQUEST);

    // 4. Prowlarr status & Torznab caps & Prometheus /metrics
    let ps = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/system/status")
                .header("x-api-key", TEST_API_KEY)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ps.status(), StatusCode::OK);

    let caps = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/torznab/all/api?t=caps")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(caps.status(), StatusCode::OK);

    let met = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/metrics")
                .header("x-api-key", TEST_API_KEY)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(met.status(), StatusCode::OK);
    let met_text = String::from_utf8(
        met.into_body().collect().await.unwrap().to_bytes().to_vec(),
    )
    .unwrap();
    assert!(met_text.contains("tws_info{version=\"1.1.2\"} 1"));
    assert!(met_text.contains("tws_feed_enabled"));
    assert!(met_text.contains("tws_autotest_enabled"));
    assert!(met_text.contains("tws_autotest_runs_total"));
    assert!(met_text.contains("tws_history_dropped_batches_total"));
    assert!(met_text.contains("tws_webhook_outbox_pending"));
    assert!(met_text.contains("tws_webhook_outbox_dead_letter"));

    // 5. MCP JSON-RPC 2.0: initialize, tools/list, resources/list, resources/read, prompts/list, tools/call
    for (method, params) in [
        ("initialize", json!({ "protocolVersion": "2024-11-05" })),
        ("ping", json!({})),
        ("tools/list", json!({})),
        ("resources/list", json!({})),
        ("resources/read", json!({ "uri": "tws://trackers" })),
        ("prompts/list", json!({})),
        (
            "tools/call",
            json!({ "name": "tws_parse_title", "arguments": { "title": "[SubsPlease] One Piece - 1122 (1080p)" } }),
        ),
    ] {
        let req = Request::builder()
            .method(Method::POST)
            .uri("/mcp")
            .header("x-api-key", TEST_API_KEY)
            .header("content-type", "application/json")
            .body(Body::from(
                json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string(),
            ))
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "MCP method {method} failed");
        let v = body_json(resp).await;
        assert!(v.get("error").is_none(), "MCP method {method} returned error: {v}");
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn integration_admin_csrf_webhooks_ssrf_and_yaml_hot_reload() {
    let (app, dir) = build_test_app();

    // Login as admin
    let login_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/admin/login")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({ "username": "admin", "password": "IntegrationPassword2026!" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(login_resp.status(), StatusCode::OK);
    let cookie = login_resp
        .headers()
        .get("set-cookie")
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let login_body = body_json(login_resp).await;
    let csrf = login_body["csrfToken"].as_str().unwrap().to_string();

    // Missing CSRF -> 403 Forbidden
    let no_csrf = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/admin/cache/clear")
                .header("cookie", &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(no_csrf.status(), StatusCode::FORBIDDEN);

    // Webhook SSRF block on loopback URL -> 400
    let ssrf_wh = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/admin/webhooks")
                .header("cookie", &cookie)
                .header("x-csrf-token", &csrf)
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({ "name": "Bad", "url": "http://127.0.0.1:8080/hook" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ssrf_wh.status(), StatusCode::BAD_REQUEST);

    // Valid Webhook CRUD
    let ok_wh = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/admin/webhooks")
                .header("cookie", &cookie)
                .header("x-csrf-token", &csrf)
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "name": "AniSync Prod",
                        "url": "https://anisync.ru/api/webhooks/tws",
                        "secret": "my-hmac-secret"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_wh.status(), StatusCode::CREATED);
    let wh_json = body_json(ok_wh).await;
    let wh_id = wh_json["id"].as_str().unwrap().to_string();
    assert_eq!(wh_json["hasSecret"], true);

    let del_wh = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/admin/webhooks/{wh_id}"))
                .header("cookie", &cookie)
                .header("x-csrf-token", &csrf)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_wh.status(), StatusCode::OK);

    // SQLite Transactional Outbox deliveries endpoint
    let outbox_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/admin/webhooks/deliveries")
                .header("cookie", &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(outbox_resp.status(), StatusCode::OK);
    let outbox_json = body_json(outbox_resp).await;
    assert!(outbox_json["stats"]["pending"].is_u64());
    assert!(outbox_json["deliveries"].is_array());

    // External gateway URL validation: blocks metadata IP, allows Docker sidecar & feed_interval_secs
    let bad_gw = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PATCH)
                .uri("/api/admin/trackers/1")
                .header("cookie", &cookie)
                .header("x-csrf-token", &csrf)
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({ "external_gateway_url": "http://169.254.169.254/v1" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_gw.status(), StatusCode::BAD_REQUEST);

    let ok_gw = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PATCH)
                .uri("/api/admin/trackers/1")
                .header("cookie", &cookie)
                .header("x-csrf-token", &csrf)
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "external_gateway_url": "http://gateway:8191/v1",
                        "external_gateway_token": "tok-123",
                        "feed_interval_secs": 300
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_gw.status(), StatusCode::OK);
    let tr_upd = body_json(ok_gw).await;
    assert_eq!(tr_upd["external_gateway_url"], "http://gateway:8191/v1");
    assert_eq!(tr_upd["has_external_gateway_token"], true);
    assert_eq!(tr_upd["feed_interval_secs"], 300);

    // Configurable Tracker Auto-Test GET / PATCH / RUN
    let at_get = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/admin/autotest")
                .header("cookie", &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(at_get.status(), StatusCode::OK);
    let at_init = body_json(at_get).await;
    assert_eq!(at_init["config"]["enabled"], false);

    let at_patch = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PATCH)
                .uri("/api/admin/autotest")
                .header("cookie", &cookie)
                .header("x-csrf-token", &csrf)
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "enabled": false,
                        "intervalMins": 15,
                        "mode": "diagnose",
                        "testQuery": "dune",
                        "includeDisabled": false,
                        "autoReloginOnExpired": true,
                        "autoDisableAfterFailures": 3,
                        "trackerIds": [4]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(at_patch.status(), StatusCode::OK);
    let at_upd = body_json(at_patch).await;
    assert_eq!(at_upd["config"]["intervalMins"], 15);
    assert_eq!(at_upd["config"]["mode"], "diagnose");
    assert_eq!(at_upd["config"]["testQuery"], "dune");
    assert_eq!(at_upd["config"]["autoDisableAfterFailures"], 3);
    assert_eq!(at_upd["config"]["trackerIds"], json!([4]));

    // Run auto-test manually (tracker #4 is disabled and includeDisabled=false -> instant 0-tracker run)
    let at_run = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/admin/autotest/run")
                .header("cookie", &cookie)
                .header("x-csrf-token", &csrf)
                .header("content-type", "application/json")
                .body(Body::from(json!({ "ignoreCooldown": true }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(at_run.status(), StatusCode::OK);
    let at_ran = body_json(at_run).await;
    assert_eq!(at_ran["runsTotal"], 1);
    assert_eq!(at_ran["history"].as_array().unwrap().len(), 1);

    // Declarative YAML hot-reload CRUD
    let yaml = r#"
id: 105
slug: int_demo
name: Integration Demo Tracker
enabled: false
mirrors:
  - https://example.org
encoding: utf-8
method: GET
search_path: "/search?q={query}"
selectors:
  row: "tr.item"
  title: "a.title"
"#;
    let save_ad = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/admin/adapters")
                .header("cookie", &cookie)
                .header("x-csrf-token", &csrf)
                .header("content-type", "application/json")
                .body(Body::from(json!({ "yaml": yaml }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(save_ad.status(), StatusCode::CREATED);
    let saved = body_json(save_ad).await;
    assert_eq!(saved["slug"], "int_demo");
    assert_eq!(saved["loadedCount"], 1);

    let del_ad = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri("/api/admin/adapters/int_demo")
                .header("cookie", &cookie)
                .header("x-csrf-token", &csrf)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_ad.status(), StatusCode::OK);

    let _ = std::fs::remove_dir_all(&dir);
}
