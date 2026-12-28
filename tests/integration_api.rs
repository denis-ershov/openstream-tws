use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tokio::sync::RwLock;
use tower::ServiceExt;

use openstream_tws::api::{AppState, build_router};
use openstream_tws::autotest::TrackerAutoTester;
use openstream_tws::config::AppConfig;
use openstream_tws::engine::SearchEngine;
use openstream_tws::feed::TrackerFeedEngine;
use openstream_tws::history::ReleaseHistoryStore;
use openstream_tws::models::AutoTestConfig;
use openstream_tws::security::{GatewayPolicy, LoginRateLimiter};
use openstream_tws::storage::StateStore;
use openstream_tws::webhooks::WebhookDispatcher;

const TEST_API_KEY: &str = "tws_integration_test_key_v100";

fn build_test_app() -> (axum::Router, PathBuf) {
    let (state, dir) = build_state();
    (build_router(state), dir)
}

fn build_state() -> (AppState, PathBuf) {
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
        .unwrap()
        .with_gateway_policy(
            GatewayPolicy::parse("http://gateway:8191/v1,https://second/v1").unwrap(),
        ),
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
    (state, dir)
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
        .oneshot(
            Request::builder()
                .uri("/healthz")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let hz = body_json(resp).await;
    assert_eq!(hz["version"], env!("CARGO_PKG_VERSION"));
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
    let met_text =
        String::from_utf8(met.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(met_text.contains(concat!(
        "tws_info{version=\"",
        env!("CARGO_PKG_VERSION"),
        "\"} 1"
    )));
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
                json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })
                    .to_string(),
            ))
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "MCP method {method} failed");
        let v = body_json(resp).await;
        assert!(
            v.get("error").is_none(),
            "MCP method {method} returned error: {v}"
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn integration_admin_csrf_webhooks_ssrf_and_yaml_hot_reload() {
    let (app, dir) = build_test_app();

    let (cookie, csrf) = admin_session(&app).await;

    for scopes in [json!([]), json!(["unknown"]), json!(["search", "unknown"])] {
        let response = app
            .clone()
            .oneshot(
                Request::post("/api/admin/api-keys")
                    .header("cookie", &cookie)
                    .header("x-csrf-token", &csrf)
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({"name":"test","scopes":scopes}).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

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

#[tokio::test]
async fn api_permissions_and_origin_are_consistent() {
    let (mut state, dir) = build_state();
    Arc::make_mut(&mut state.config).public_url = None;
    let mut headers = axum::http::HeaderMap::new();
    headers.insert("x-forwarded-host", "untrusted.invalid".parse().unwrap());
    assert_eq!(state.resolve_base_url(&headers), "http://localhost:9117");
    let (_, read) = state
        .store
        .create_api_key("read".into(), Some(vec!["read_trackers".into()]))
        .await
        .unwrap();
    let (_, search) = state
        .store
        .create_api_key("search".into(), Some(vec!["search".into()]))
        .await
        .unwrap();
    let app = build_router(state);
    for uri in [
        "/torznab/all/api?t=search",
        "/torznab/4/api?t=tvsearch",
        "/api/tws/v1/search",
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(uri)
                    .header("x-api-key", &read)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
    for (key, expected) in [(&search, StatusCode::UNAUTHORIZED), (&read, StatusCode::OK)] {
        let body = json!({"jsonrpc":"2.0","id":1,"method":"resources/read","params":{"uri":"tws://trackers"}});
        let response = app
            .clone()
            .oneshot(
                Request::post("/mcp")
                    .header("x-api-key", key)
                    .header("content-type", "application/json")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), expected);
    }
    drop(app);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn grants_are_scoped_and_deleted_keys_stay_deleted() {
    let dir = std::env::temp_dir().join(format!("tws_grants_{}", uuid::Uuid::new_v4()));
    let open = || {
        StateStore::load_or_init(&dir, "test-only", Some(TEST_API_KEY.into()), 5, vec![]).unwrap()
    };
    let store = open();
    for scopes in [
        vec![],
        vec!["unknown".into()],
        vec!["search".into(), "invalid".into()],
    ] {
        assert!(
            store
                .create_api_key("invalid".into(), Some(scopes))
                .await
                .is_err()
        );
    }
    let id = store.list_api_keys_public().await.remove(0).id;
    let target = "https://example.org/item";
    let grant = store.download_grant(TEST_API_KEY, 1, target).await.unwrap();
    assert!(store.allows_grant(&grant, 1, target).await);
    assert!(!store.allows_grant(&grant, 2, target).await);
    assert!(!store.allows_grant(&grant, 1, "other").await);
    assert!(!store.allows_grant(&grant[1..], 1, target).await);
    let tmp = dir.join("state.json.tmp");
    std::fs::create_dir(&tmp).unwrap();
    assert!(store.delete_api_key(&id).await.is_err());
    assert_eq!(store.list_api_keys_public().await.len(), 1);
    assert!(store.verify_api_key_with_scope(TEST_API_KEY, None).await);
    std::fs::remove_dir(tmp).unwrap();
    assert!(store.delete_api_key(&id).await.unwrap());
    assert!(!store.allows_grant(&grant, 1, target).await);
    drop(store);
    assert!(open().list_api_keys_public().await.is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn protected_settings_survive_restart_and_reject_stale_sessions() {
    let dir = std::env::temp_dir().join(format!("tws_settings_{}", uuid::Uuid::new_v4()));
    let open = || StateStore::load_or_init(&dir, "test-only", None, 5, vec![]).unwrap();
    let store = open();
    let proxy = "https://local:fixture@example.org";
    let snapshot = store
        .update_tracker(4, |t, secret| {
            t.proxy_url = Some(proxy.into());
            t.cookie_enc = Some(secret.encrypt("manual")?);
            Ok(())
        })
        .await
        .unwrap()
        .unwrap();
    assert_eq!(snapshot.permitted_mirrors().len(), 1);
    assert!(
        store
            .save_session(&snapshot, "new", None, false)
            .await
            .is_err()
    );
    store
        .save_session(&snapshot, "new", None, true)
        .await
        .unwrap();
    assert!(
        store
            .save_session(&snapshot, "stale", None, true)
            .await
            .is_err()
    );
    assert!(store.webhook_secret(&Some("damaged".into())).is_err());
    assert!(store.webhook_secret(&None).unwrap().is_none());
    drop(store);
    assert!(
        !std::fs::read_to_string(dir.join("state.json"))
            .unwrap()
            .contains(proxy)
    );
    let store = open();
    let tracker = store.get_tracker_by_id(4).await.unwrap();
    assert_eq!(tracker.proxy_url.as_deref(), Some(proxy));
    assert!(tracker.cookie_enc.is_none());
    assert_eq!(
        store.decrypt_opt(&tracker.session_cookie_enc).as_deref(),
        Some("new")
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn scoped_download_requires_a_header_and_does_not_authorize_other_endpoints() {
    let (state, dir) = build_state();
    let target = "magnet:?xt=urn:btih:0123456789012345678901234567890123456789";
    let grant = state
        .store
        .download_grant(TEST_API_KEY, 1, target)
        .await
        .unwrap();
    let app = build_router(state);
    let path = format!("/1/download?guid={}", urlencoding::encode(target));
    for (uri, header, expected) in [
        (
            format!("{path}&grant={}", urlencoding::encode(&grant)),
            false,
            StatusCode::UNAUTHORIZED,
        ),
        (
            "/api/tws/v1/trackers".to_owned(),
            true,
            StatusCode::UNAUTHORIZED,
        ),
        (path, true, StatusCode::FOUND),
    ] {
        let mut req = Request::builder().uri(uri);
        if header {
            req = req.header("x-tws-download-grant", &grant);
        }
        let resp = app
            .clone()
            .oneshot(req.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), expected);
    }
    drop(app);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn tracker_setup_imports_once_and_preserves_admin_changes() {
    let dir = std::env::temp_dir().join(format!("tws_setup_{}", uuid::Uuid::new_v4()));
    let open = || StateStore::load_or_init(&dir, "test-only", None, 5, vec![]).unwrap();
    let store = open();
    let path = dir.join("accounts.json");
    let account = json!({"username":"test","password":"fixture-password"});
    let input = json!({"kinozal":account,"rutracker":account,"riperam":account});
    std::fs::write(&path, input.to_string()).unwrap();
    assert_eq!(store.provision_tracker_accounts(&path).await.unwrap(), 3);
    for id in [4, 5, 7] {
        let t = store.get_tracker_by_id(id).await.unwrap();
        assert!(t.enabled && !t.allow_insecure_tls);
        assert_eq!(
            store.decrypt_opt(&t.password_enc).as_deref(),
            Some("fixture-password")
        );
    }
    assert!(
        !std::fs::read_to_string(dir.join("state.json"))
            .unwrap()
            .contains("fixture-password")
    );
    store
        .update_tracker(4, |t, _| {
            t.enabled = false;
            Ok(())
        })
        .await
        .unwrap();
    store
        .update_tracker(8, |t, _| {
            assert_eq!(t.mirrors, ["https://torrent.by"]);
            assert!(!t.allow_insecure_tls);
            t.allow_insecure_tls = true;
            t.mirrors.push("http://torrent.by".into());
            Ok(())
        })
        .await
        .unwrap();
    drop(store);
    let store = open();
    assert_eq!(store.provision_tracker_accounts(&path).await.unwrap(), 0);
    assert!(!store.get_tracker_by_id(4).await.unwrap().enabled);
    let public = store.get_tracker_by_id(8).await.unwrap();
    assert_eq!(public.mirrors, ["https://torrent.by"]);
    assert!(!public.allow_insecure_tls);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn tracker_import_rejects_nonstandard_destination_without_partial_changes() {
    let dir = std::env::temp_dir().join(format!("tws_reject_{}", uuid::Uuid::new_v4()));
    let store = StateStore::load_or_init(&dir, "test-only", None, 5, vec![]).unwrap();
    store
        .update_tracker(5, |t, _| {
            t.mirrors[0] = "https://example.org".into();
            Ok(())
        })
        .await
        .unwrap();
    let path = dir.join("accounts.json");
    let account = json!({"username":"test","password":"fixture-password"});
    std::fs::write(
        &path,
        json!({"kinozal":account,"rutracker":account}).to_string(),
    )
    .unwrap();
    assert!(store.provision_tracker_accounts(&path).await.is_err());
    assert!(!store.get_tracker_by_id(4).await.unwrap().has_credentials());
    std::fs::write(&path, r#"{"unknown":"sensitive-fixture"}"#).unwrap();
    let err = store.provision_tracker_accounts(&path).await.unwrap_err();
    assert!(!err.to_string().contains("sensitive-fixture"));
    let _ = std::fs::remove_dir_all(dir);
}

async fn admin_session(app: &axum::Router) -> (String, String) {
    // Login as admin
    let login_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/admin/login")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({ "username": "admin", "password": "IntegrationPassword2026!" })
                        .to_string(),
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

    (cookie, csrf)
}

#[tokio::test]
async fn gateway_patch_preserves_credentials_and_commits_atomically() {
    let (state, dir) = build_state();
    let store = state.store.clone();
    let config = state.config.clone();
    let app = build_router(state);
    let (cookie, csrf) = admin_session(&app).await;
    let patch = |payload: serde_json::Value, token: &str| {
        app.clone().oneshot(
            Request::builder()
                .method(Method::PATCH)
                .uri("/api/admin/trackers/4")
                .header("cookie", &cookie)
                .header("x-csrf-token", token)
                .header("content-type", "application/json")
                .body(Body::from(payload.to_string()))
                .unwrap(),
        )
    };
    let first = "http://gateway:8191/v1";
    let second = "https://second/v1";
    let setup = json!({"username":"test","password":"fixture-password","cookie":"sid=fixture"});
    let saved = patch(setup, &csrf).await.unwrap();
    assert_eq!(saved.status(), StatusCode::OK);
    let view = body_json(saved).await;
    assert_eq!(view["gateway_status"], "disabled");
    assert_eq!(view["search_deadline_ms"], config.search_deadline_ms);
    store
        .update_tracker(4, |t, _| {
            t.external_gateway_url = Some("https://revoked/v1".to_string());
            Ok(())
        })
        .await
        .unwrap();
    let revoked = body_json(patch(json!({"timeout_secs":60}), &csrf).await.unwrap()).await;
    assert_eq!(revoked["gateway_status"], "blocked");
    let enable = json!({"external_gateway_url":first,"external_gateway_token":"fixture-one"});
    assert_eq!(
        patch(enable.clone(), "invalid").await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        patch(json!({"external_gateway_token":"orphan"}), &csrf)
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        patch(
            json!({"external_gateway_url": first,"external_gateway_token":"bad\nvalue"}),
            &csrf
        )
        .await
        .unwrap()
        .status(),
        StatusCode::BAD_REQUEST
    );
    let response = patch(enable, &csrf).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let view = body_json(response).await;
    assert_eq!(view["gateway_status"], "allowed");
    assert!(!view.to_string().contains("fixture"));
    assert_eq!(
        patch(
            json!({"external_gateway_url":"http://GATEWAY:8191/v1/"}),
            &csrf
        )
        .await
        .unwrap()
        .status(),
        StatusCode::OK
    );
    let saved = store.get_tracker_by_id(4).await.unwrap();
    assert_eq!(
        store
            .decrypt_opt(&saved.external_gateway_token_enc)
            .as_deref(),
        Some("fixture-one")
    );
    assert_eq!(
        store.decrypt_opt(&saved.password_enc).as_deref(),
        Some("fixture-password")
    );
    assert_eq!(
        store.decrypt_opt(&saved.cookie_enc).as_deref(),
        Some("sid=fixture")
    );
    let disk = std::fs::read(dir.join("state.json")).unwrap();
    for url in [
        "http://unknown:8191/v1",
        "http://gateway:8191/v2",
        "https://public.example/v1",
    ] {
        assert_eq!(
            patch(
                json!({"external_gateway_url":url,"clear_password":true}),
                &csrf
            )
            .await
            .unwrap()
            .status(),
            StatusCode::BAD_REQUEST
        );
    }
    let tmp = dir.join("state.json.tmp");
    std::fs::create_dir(&tmp).unwrap();
    let change = json!({"external_gateway_url":second});
    assert_eq!(
        patch(change.clone(), &csrf).await.unwrap().status(),
        StatusCode::INTERNAL_SERVER_ERROR
    );
    std::fs::remove_dir(&tmp).unwrap();
    assert_eq!(std::fs::read(dir.join("state.json")).unwrap(), disk);
    let unchanged = store.get_tracker_by_id(4).await.unwrap();
    assert_eq!(unchanged.external_gateway_url.as_deref(), Some(first));
    assert_eq!(
        store
            .decrypt_opt(&unchanged.external_gateway_token_enc)
            .as_deref(),
        Some("fixture-one")
    );
    assert_eq!(patch(change, &csrf).await.unwrap().status(), StatusCode::OK);
    assert!(
        store
            .get_tracker_by_id(4)
            .await
            .unwrap()
            .external_gateway_token_enc
            .is_none()
    );
    assert_eq!(
        patch(
            json!({"external_gateway_url":first,"external_gateway_token":"fixture-two"}),
            &csrf
        )
        .await
        .unwrap()
        .status(),
        StatusCode::OK
    );
    let restarted =
        StateStore::load_or_init(&dir, &config.master_key, None, 5, Vec::new()).unwrap();
    let reloaded = restarted.get_tracker_by_id(4).await.unwrap();
    assert_eq!(reloaded.external_gateway_url.as_deref(), Some(first));
    assert_eq!(
        restarted
            .decrypt_opt(&reloaded.external_gateway_token_enc)
            .as_deref(),
        Some("fixture-two")
    );
    assert_eq!(
        restarted.decrypt_opt(&reloaded.password_enc).as_deref(),
        Some("fixture-password")
    );
    assert_eq!(
        restarted.decrypt_opt(&reloaded.cookie_enc).as_deref(),
        Some("sid=fixture")
    );
    assert_eq!(
        patch(json!({"external_gateway_url":""}), &csrf)
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let cleared = store.get_tracker_by_id(4).await.unwrap();
    assert!(cleared.external_gateway_token_enc.is_none() && cleared.external_gateway_url.is_none());
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn diagnostic_autotest_respects_search_cooldown_without_counting_a_failure() {
    let (state, dir) = build_state();
    let first = state.engine.probe_tracker_search(4, "fixture", true).await;
    assert_eq!(first.diagnostics[0].failure_stage, Some("login"));
    state
        .autotest
        .update_config(AutoTestConfig {
            enabled: false,
            tracker_ids: vec![4],
            include_disabled: true,
            mode: "diagnose".to_string(),
            ..Default::default()
        })
        .await
        .unwrap();
    let report = state.autotest.run_now(false).await;
    assert_eq!(report.last_failed, 0);
    assert_eq!(report.last_results.len(), 1);
    let result = &report.last_results[0];
    assert!(result.skipped);
    assert_eq!(result.failure_stage, Some("cooldown"));
    assert!(!result.gateway_attempted);
    assert_eq!(result.consecutive_failures, 0);
    drop(state);
    let _ = std::fs::remove_dir_all(dir);
}
