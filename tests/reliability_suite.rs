use std::collections::HashMap;
use std::sync::Arc;

use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Utc;
use rusqlite::{Connection, params};
use tokio::task::JoinSet;

use openstream_tws::encoding::TrackerEncoding;
use openstream_tws::engine::SearchEngine;
use openstream_tws::history::{FeedCheckpoint, ReleaseHistoryStore};
use openstream_tws::models::{SearchRequest, TrackerRelease, WebhookRecord};
use openstream_tws::storage::{StateStore, default_trackers};
use openstream_tws::trackers::{TrackerAuthContext, transport_get_html};
use openstream_tws::transport::AccessState;

fn make_release(
    indexer_id: u32,
    indexer: &str,
    guid: &str,
    title: &str,
    hash: Option<&str>,
) -> TrackerRelease {
    TrackerRelease {
        title: title.to_string(),
        guid: guid.to_string(),
        info_url: Some(guid.to_string()),
        download_target: None,
        magnet_url: hash.map(|h| format!("magnet:?xt=urn:btih:{h}")),
        info_hash: hash.map(ToOwned::to_owned),
        indexer: indexer.to_string(),
        indexer_id,
        size: Some(8_500_000_000),
        seeders: Some(150),
        leechers: Some(10),
        publish_date: None,
        categories: vec![5000],
        imdb_id: None,
    }
}

// 1. Production Readiness: реальная миграция SQLite базы `v1.0.0` → `v1.1.1`:
// - старая схема без `content_id`, `revision`, `episodes_max`, `episodes_json`, `previous_info_hash`,
// - старые строки `release_id = 'btih:...'`, дубликаты на разных трекерах, смена зеркала до миграции,
// - сохранность всех исторических `release_events` и отсутствие дублей при обновлении темы с новым `info_hash`.
#[test]
fn migration_from_v1_0_0_schema_preserves_events_and_upgrades_btih_rows() {
    let dir = std::env::temp_dir().join(format!("tws_mig_v100_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join("history.db");

    let old_hash = "1111111111111111111111111111111111111111";
    let new_hash = "2222222222222222222222222222222222222222";
    let dup_hash = "3333333333333333333333333333333333333333";

    // Создаём точную схему v1.0.0 вручную
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE releases (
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
             CREATE TABLE release_events (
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
             );",
        )
        .unwrap();

        let ts = "2026-12-20T12:00:00Z";
        conn.execute(
            "INSERT INTO releases (release_id, indexer_id, indexer, guid, info_hash, title, episodes_label, size, seeders, leechers, first_seen_at, last_seen_at)
             VALUES (?1, 1, 'RuTor', 'https://rutor.info/torrent/7777', ?2, 'Solo Leveling S01E01-08 (2025) 1080p', '1-8', 1000, 90, 5, ?3, ?3)",
            params![format!("btih:{old_hash}"), old_hash, ts],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO release_events (event_type, release_id, indexer_id, indexer, title, guid, info_hash, episodes_label, created_at)
             VALUES ('release.created', ?1, 1, 'RuTor', 'Solo Leveling S01E01-08 (2025) 1080p', 'https://rutor.info/torrent/7777', ?2, '1-8', ?3)",
            params![format!("btih:{old_hash}"), old_hash, ts],
        )
        .unwrap();
    }

    // Открываем через v1.1.1 — миграция должна пройти без ошибок и быть идемпотентной
    let store = ReleaseHistoryStore::open(&dir).unwrap();
    drop(store);
    let store = ReleaseHistoryStore::open(&dir).unwrap();

    // 1) Старое событие сохранено и читается корректно
    let (before_evs, cursor_before) = store.changes_since(0, 100).unwrap();
    assert_eq!(before_evs.len(), 1);
    assert_eq!(before_evs[0].event_type, "release.created");

    // 2) В той же теме вышла 9-я серия, сменился info_hash И сменилось зеркало rutor.info -> rutor.is!
    let updated = make_release(
        1,
        "RuTor",
        "https://rutor.is/torrent/7777",
        "Solo Leveling S01E01-09 (2025) 1080p",
        Some(new_hash),
    );
    let emitted = store.ingest_releases(&[updated]).unwrap();
    let types: Vec<&str> = emitted.iter().map(|e| e.event_type.as_str()).collect();
    assert_eq!(
        types,
        vec!["release.episodes_added", "release.infohash_changed"]
    );
    assert_eq!(emitted[1].previous_info_hash.as_deref(), Some(old_hash));

    // В базе осталась ровно 1 запись для этой публикации (старая btih-строка обновлена in-place)
    let recent = store.recent_releases(20).unwrap();
    assert_eq!(recent.len(), 1);
    assert!(recent[0].listing_id.starts_with("tws:"));
    assert_eq!(
        recent[0].content_id.as_deref(),
        Some(format!("btih:{new_hash}").as_str())
    );
    assert_eq!(recent[0].revision, 2);

    // 3) Дубликат с тем же content_id на ДРУГОМ трекере создаёт отдельную публикацию (свой listing_id)
    let other_tracker = make_release(
        8,
        "torrent.by",
        "https://torrent.by/9991/",
        "Dune Part Two (2024) 2160p",
        Some(dup_hash),
    );
    let same_content_rutor = make_release(
        1,
        "RuTor",
        "https://rutor.info/torrent/8888",
        "Dune Part Two (2024) 2160p",
        Some(dup_hash),
    );
    let evs_dup = store
        .ingest_releases(&[other_tracker, same_content_rutor])
        .unwrap();
    assert_eq!(evs_dup.len(), 2);
    assert_ne!(evs_dup[0].listing_id, evs_dup[1].listing_id);
    assert_eq!(evs_dup[0].content_id, evs_dup[1].content_id);

    let (after_evs, _) = store.changes_since(cursor_before, 100).unwrap();
    assert_eq!(after_evs.len(), 4);

    let _ = std::fs::remove_dir_all(&dir);
}

// 2. Production Readiness: перезапуск сервиса при 1000 ожидающих Webhooks в SQLite Outbox
// — ни одна задача не теряется после полного закрытия и повторного открытия SQLite.
#[test]
fn sqlite_outbox_survives_restart_with_1000_pending_webhooks() {
    let dir = std::env::temp_dir().join(format!("tws_outbox_1000_{}", uuid::Uuid::new_v4()));
    let hook = WebhookRecord {
        id: "wh-anisync".to_string(),
        name: "AniSync".to_string(),
        url: "https://anisync.ru/api/webhooks/tws".to_string(),
        enabled: true,
        events: vec!["*".to_string()],
        query_filter: None,
        secret_enc: None,
        created_at: Utc::now(),
        last_delivery_at: None,
        last_status: None,
    };

    {
        let store = ReleaseHistoryStore::open(&dir).unwrap();
        for i in 0..1000_u32 {
            let rel = make_release(
                1,
                "RuTor",
                &format!("https://rutor.info/torrent/{}", 50000 + i),
                &format!("Release #{i} S01E01 1080p"),
                None,
            );
            store
                .ingest_releases_with_webhooks(&[rel], std::slice::from_ref(&hook))
                .unwrap();
        }
        assert_eq!(store.webhook_outbox_stats().pending, 1000);
    }

    // Полный "перезапуск" — открываем SQLite заново
    let reopened = ReleaseHistoryStore::open(&dir).unwrap();
    let stats = reopened.webhook_outbox_stats();
    assert_eq!(stats.pending, 1000);
    assert_eq!(stats.delivered, 0);
    assert_eq!(stats.dead_letter, 0);

    // Вычитываем и подтверждаем первые 500
    let batch1 = reopened.due_webhook_deliveries(500).unwrap();
    assert_eq!(batch1.len(), 500);
    for d in batch1 {
        reopened.mark_webhook_delivered(d.id, 200).unwrap();
    }
    assert_eq!(reopened.webhook_outbox_stats().pending, 500);
    assert_eq!(reopened.webhook_outbox_stats().delivered, 500);

    let _ = std::fs::remove_dir_all(&dir);
}

// 3. Production Readiness: атомарный commit Feed Engine (Zero-Drop ACK)
// — даже при полном отказе асинхронной очереди, `ingest_feed_batch_atomic` фиксирует
// releases + release_events + webhook_deliveries + feed_checkpoints в одной транзакции.
#[test]
fn feed_atomic_commit_persists_releases_outbox_and_checkpoint_together() {
    let dir = std::env::temp_dir().join(format!("tws_feed_atomic_{}", uuid::Uuid::new_v4()));
    let store = ReleaseHistoryStore::open(&dir).unwrap();

    let hook = WebhookRecord {
        id: "wh-feed".to_string(),
        name: "FeedSub".to_string(),
        url: "https://anisync.ru/hook".to_string(),
        enabled: true,
        events: vec!["release.created".to_string()],
        query_filter: None,
        secret_enc: None,
        created_at: Utc::now(),
        last_delivery_at: None,
        last_status: None,
    };

    let releases = vec![
        make_release(
            1,
            "RuTor",
            "https://rutor.info/torrent/9001",
            "Show A S01E01 1080p",
            None,
        ),
        make_release(
            1,
            "RuTor",
            "https://rutor.info/torrent/9002",
            "Show B S01E01 1080p",
            None,
        ),
    ];
    let cp = FeedCheckpoint {
        tracker_id: 1,
        slug: "rutor".to_string(),
        last_run_at: Some(Utc::now().to_rfc3339()),
        last_ok_at: Some(Utc::now().to_rfc3339()),
        last_top_guid: Some("https://rutor.info/torrent/9001".to_string()),
        last_fetched: 2,
        last_error: None,
        pages_scanned: 2,
        gap_detected: true,
    };

    let emitted = store
        .ingest_feed_batch_atomic(&releases, &[hook], &cp)
        .unwrap();
    assert_eq!(emitted.len(), 2);
    assert_eq!(store.stats().tracked_releases, 2);
    assert_eq!(store.webhook_outbox_stats().pending, 1);

    let cps = store.list_feed_checkpoints();
    assert_eq!(cps.len(), 1);
    assert_eq!(cps[0].pages_scanned, 2);
    assert!(cps[0].gap_detected);
    assert_eq!(
        cps[0].last_top_guid.as_deref(),
        Some("https://rutor.info/torrent/9001")
    );

    let mut interrupted = cp.clone();
    interrupted.last_top_guid = None;
    interrupted.last_ok_at = None;
    interrupted.gap_detected = true;
    let item = make_release(
        1,
        "RuTor",
        "https://rutor.info/torrent/9003",
        "Show A S01E03 1080p",
        None,
    );
    assert_eq!(
        store
            .ingest_feed_batch_atomic(std::slice::from_ref(&item), &[], &interrupted)
            .unwrap()
            .len(),
        1
    );
    drop(store);
    let recovered = ReleaseHistoryStore::open(&dir).unwrap();
    assert_eq!(
        recovered.list_feed_checkpoints()[0].last_top_guid,
        cp.last_top_guid
    );
    interrupted.last_top_guid = Some(item.guid.clone());
    interrupted.gap_detected = false;
    assert!(
        recovered
            .ingest_feed_batch_atomic(&[item], &[], &interrupted)
            .unwrap()
            .is_empty()
    );
    assert!(!recovered.list_feed_checkpoints()[0].gap_detected);
    drop(recovered);
    let _ = std::fs::remove_dir_all(&dir);
}

// 4. Production Readiness: 100 одновременных поисковых запросов через Singleflight
// завершаются быстро и без дедлоков/зависаний.
#[tokio::test]
async fn hundred_concurrent_searches_complete_cleanly_via_singleflight() {
    let dir = std::env::temp_dir().join(format!("tws_conc100_{}", uuid::Uuid::new_v4()));
    let store = Arc::new(
        StateStore::load_or_init(
            &dir,
            "concurrency-test-master-key-0123456789",
            None,
            5,
            Vec::new(),
        )
        .unwrap(),
    );
    let history = Arc::new(ReleaseHistoryStore::open(&dir).unwrap());
    let engine = Arc::new(SearchEngine::new(
        store,
        history,
        None,
        HashMap::new(),
        60,
        16 * 1024 * 1024,
        3_000,
        4,
    ));

    let mut set = JoinSet::new();
    for i in 0..100_usize {
        let eng = Arc::clone(&engine);
        set.spawn(async move {
            // Запрашиваем выключенный трекер #4, чтобы не ходить в реальный интернет,
            // но полноценно прогнать 100 конкурентных запросов через Singleflight + cache_key + Semaphore.
            eng.search(SearchRequest {
                query: "frieren".to_string(),
                imdb_id: None,
                categories: vec![5000],
                indexer_ids: Some(vec![4]),
                include_disabled: false,
                ignore_cooldown: false,
                limit: 10 + (i % 50),
                bypass_cache: false,
            })
            .await
        });
    }

    let mut finished = 0usize;
    while let Some(res) = set.join_next().await {
        let outcome = res.unwrap();
        assert!(!outcome.partial);
        finished += 1;
    }
    assert_eq!(finished, 100);

    let _ = std::fs::remove_dir_all(&dir);
}

// 5. Production Readiness: External Gateway — проверка FlareSolverr v3 UA/Cookie handoff
// при 403 + корректная деградация при недоступности шлюза.
#[tokio::test]
async fn external_gateway_ua_handoff_and_unavailable_gateway_handling() {
    let app = Router::new()
        .route(
            "/protected",
            get(|| async { (StatusCode::FORBIDDEN, "<html>Cloudflare 403</html>") }),
        )
        .route(
            "/flaresolverr/v1",
            post(|Json(body): Json<serde_json::Value>| async move {
                assert_eq!(body["cmd"], "request.get");
                assert!(body.get("headers").is_none());
                let future = Utc::now().timestamp() + 7200;
                Json(serde_json::json!({
                    "status": "ok",
                    "version": "3.3.21",
                    "solution": {
                        "status": 200,
                        "response": "<html><table><tr><td><a href=\"/torrent/42\">Protected OK</a></td></tr></table></html>",
                        "cookies": [
                            { "name": "cf_clearance", "value": "clear_v3", "expiry": future }
                        ],
                        "userAgent": "Mozilla/5.0 FlareSolverr/3.3.21"
                    }
                }))
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let cfg = default_trackers(5).into_iter().next().unwrap();
    let auth = TrackerAuthContext::new(
        None,
        None,
        None,
        Some(format!("http://{addr}/flaresolverr/v1")),
        None,
    )
    .with_gateway_policy(
        openstream_tws::security::GatewayPolicy::parse(&format!("http://{addr}/flaresolverr/v1"))
            .unwrap(),
    );

    let client = reqwest::Client::new();
    let html = transport_get_html(
        &client,
        &format!("http://{addr}/protected"),
        &cfg,
        &auth,
        TrackerEncoding::Utf8,
    )
    .await
    .unwrap();
    assert!(html.contains("Protected OK"));
    assert!(auth.used_gateway());
    assert_eq!(
        auth.take_refreshed_cookie().as_deref(),
        Some("cf_clearance=clear_v3")
    );
    assert_eq!(
        auth.take_refreshed_user_agent().as_deref(),
        Some("Mozilla/5.0 FlareSolverr/3.3.21")
    );

    // Сценарий: шлюз недоступен (мёртвый порт) — должна вернуться чистая NetworkError без паники
    srv.abort();
    let auth_dead = TrackerAuthContext::new(
        None,
        None,
        None,
        Some("http://127.0.0.1:1/v1".to_string()),
        None,
    )
    .with_gateway_policy(
        openstream_tws::security::GatewayPolicy::parse("http://127.0.0.1:1/v1").unwrap(),
    );
    let err = transport_get_html(
        &client,
        "http://127.0.0.1:1/protected",
        &cfg,
        &auth_dead,
        TrackerEncoding::Utf8,
    )
    .await
    .unwrap_err();
    let te = openstream_tws::transport::TransportError::from_anyhow(&err);
    assert_eq!(te.state, AccessState::NetworkError);
}

#[test]
fn filter_then_limit_keeps_the_501st_match_and_omits_secrets() {
    use openstream_tws::api::tws::{TwsFilterParams, filter_and_enrich};
    let mut releases =
        vec![make_release(1, "A", "https://example.org/a", "Example 720p", None); 500];
    releases.push(make_release(
        2,
        "B",
        "https://example.org/b",
        "Example 2160p",
        None,
    ));
    let params = TwsFilterParams {
        quality: Some("2160p".into()),
        limit: Some(1),
        apikey: Some("test-only".into()),
        ..Default::default()
    };
    let result = filter_and_enrich(releases, &params, "https://tws.test");
    assert_eq!(result.len(), 1);
    let link = result[0].download_url.as_deref().unwrap();
    assert!(link.starts_with("https://tws.test/2/download?guid="));
    assert!(!link.contains("apikey") && !link.contains("test-only"));
}

#[test]
fn documented_yaml_still_loads() {
    use openstream_tws::trackers::declarative::DeclarativeTrackerSpec;
    let spec: DeclarativeTrackerSpec =
        yaml_serde::from_str(include_str!("../docs/declarative-tracker.example.yaml")).unwrap();
    assert_eq!(spec.to_tracker_config().unwrap().id, 101);
}

#[tokio::test]
async fn kinozal_keeps_search_denial_separate_from_home_and_gateway_errors() {
    use openstream_tws::trackers::{TrackerAdapter, kinozal::KinozalAdapter};
    use openstream_tws::transport::{TransportError, diagnose_tracker};
    let denied = || async {
        (
            StatusCode::FORBIDDEN,
            [
                ("cf-mitigated", "challenge"),
                ("set-cookie", "session=fixture"),
            ],
            "interactive check",
        )
    };
    let app = Router::new()
        .route("/", get(|| async { "home" }))
        .route("/browse.php", get(denied))
        .route("/takelogin.php", post(denied))
        .route(
            "/gateway",
            post(|| async {
                Json(serde_json::json!({"status":"error","message":"private fixture"}))
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let mut cfg = default_trackers(12)
        .into_iter()
        .find(|t| t.slug == "kinozal")
        .unwrap();
    cfg.mirrors = vec![base.clone()];
    cfg.external_gateway_url = Some(format!("{base}/gateway"));
    let auth = TrackerAuthContext::new(
        Some("test".into()),
        Some("test".into()),
        None,
        cfg.external_gateway_url.clone(),
        None,
    )
    .with_gateway_policy(
        openstream_tws::security::GatewayPolicy::parse(
            cfg.external_gateway_url.as_deref().unwrap(),
        )
        .unwrap(),
    );
    let report = diagnose_tracker(&client, &cfg, &auth).await;
    let m = &report.mirrors[0];
    assert_eq!(m.access_state, AccessState::Available);
    assert_eq!(m.search_http_status, Some(403));
    assert_eq!(m.search_access_state, Some(AccessState::ChallengeRequired));
    assert_eq!(m.gateway_access_state, Some(AccessState::NetworkError));
    assert!(
        !m.gateway_error
            .as_deref()
            .unwrap()
            .contains("private fixture")
    );
    let err = KinozalAdapter
        .login(&client, &base, &auth)
        .await
        .unwrap_err();
    assert_eq!(
        TransportError::from_anyhow(&err).state,
        AccessState::ChallengeRequired
    );
    let err = transport_get_html(
        &client,
        &format!("{base}/browse.php"),
        &cfg,
        &auth,
        TrackerEncoding::Windows1251,
    )
    .await
    .unwrap_err();
    let cause = TransportError::from_anyhow(&err);
    assert_eq!(cause.http_status, Some(403));
    assert!(cause.message.contains("шлюз") && !cause.message.contains("private fixture"));
    server.abort();
}
