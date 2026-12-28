use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::RwLock;
use tracing_subscriber::EnvFilter;

use openstream_tws::api::{AppState, build_router};
use openstream_tws::autotest::TrackerAutoTester;
use openstream_tws::config::AppConfig;
use openstream_tws::engine::SearchEngine;
use openstream_tws::feed::TrackerFeedEngine;
use openstream_tws::history::ReleaseHistoryStore;
use openstream_tws::models::AutoTestConfig;
use openstream_tws::security::LoginRateLimiter;
use openstream_tws::storage::StateStore;
use openstream_tws::trackers::declarative::load_declarative_specs;
use openstream_tws::webhooks::WebhookDispatcher;

/// Встроенный healthcheck (`openstream-tws --healthcheck`) без зависимости от `curl` в Docker-образе.
fn run_healthcheck() -> i32 {
    let port: u16 = std::env::var("TWS_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(9117);
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_secs(3)) else {
        return 1;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
    let req = format!("GET /ping HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    if stream.write_all(req.as_bytes()).is_err() {
        return 1;
    }
    let mut buf = [0u8; 256];
    match stream.read(&mut buf) {
        Ok(n) if n > 0 => {
            let head = String::from_utf8_lossy(&buf[..n]);
            if head.starts_with("HTTP/1.1 200") || head.starts_with("HTTP/1.0 200") {
                0
            } else {
                1
            }
        }
        _ => 1,
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    if std::env::args().any(|a| a == "--healthcheck") {
        std::process::exit(run_healthcheck());
    }

    let config = Arc::new(AppConfig::from_env());

    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| {
                EnvFilter::new(format!("{},html5ever=error", config.log_level))
            }),
        )
        .init();

    // Production-гейт: запрещаем запуск с небезопасными дефолтами в production-режиме
    config.validate_startup()?;
    let gateway_urls = std::env::var_os("TWS_TRUSTED_GATEWAY_URLS").unwrap_or_default();
    let gateway_policy = openstream_tws::security::GatewayPolicy::parse(
        gateway_urls
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("TWS_TRUSTED_GATEWAY_URLS требует UTF-8"))?,
    )
    .map_err(|e| anyhow::anyhow!("TWS_TRUSTED_GATEWAY_URLS — {e}"))?;
    if !config.production_mode && (config.admin_password_is_weak() || config.master_key_is_default)
    {
        tracing::warn!(
            "Running in development mode with default/weak credentials; set TWS_ADMIN_PASSWORD and TWS_MASTER_KEY before deploying to production"
        );
    }

    let declarative_specs = load_declarative_specs(&config.data_dir);
    let extra_trackers: Vec<_> = declarative_specs
        .values()
        .filter_map(|s| s.to_tracker_config().ok())
        .collect();

    let store = Arc::new(
        StateStore::load_or_init(
            &config.data_dir,
            &config.master_key,
            config.initial_api_key.clone(),
            config.default_timeout_secs,
            extra_trackers,
        )?
        .with_gateway_policy(gateway_policy.clone()),
    );

    for tracker in store.trackers().await {
        if tracker
            .external_gateway_url
            .as_deref()
            .is_some_and(|url| gateway_policy.authorize(url).is_err())
        {
            tracing::warn!(
                tracker_id = tracker.id,
                "Сохранённый шлюз заблокирован политикой TWS_TRUSTED_GATEWAY_URLS"
            );
        }
    }

    if let Some(path) = std::env::var_os("TWS_TRACKER_ACCOUNTS_FILE").filter(|p| !p.is_empty()) {
        anyhow::ensure!(
            !config.master_key_is_default,
            "Для импорта задайте собственный TWS_MASTER_KEY"
        );
        let count = store
            .provision_tracker_accounts(std::path::Path::new(&path))
            .await?;
        tracing::info!(count, "Завершена первичная настройка трекеров");
    }

    let history = Arc::new(ReleaseHistoryStore::open(&config.data_dir)?);
    let webhooks = WebhookDispatcher::spawn(Arc::clone(&store), Arc::clone(&history));

    let engine = Arc::new(SearchEngine::new(
        Arc::clone(&store),
        Arc::clone(&history),
        Some(Arc::clone(&webhooks)),
        declarative_specs,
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
        config.feed_interval_secs,
    );

    let default_autotest = AutoTestConfig {
        enabled: config.autotest_enabled,
        interval_mins: config.autotest_interval_mins,
        test_query: config.autotest_query.clone(),
        ..Default::default()
    };
    let effective_autotest = store.auto_test_config(default_autotest).await;
    let autotest =
        TrackerAutoTester::spawn(Arc::clone(&engine), Arc::clone(&store), effective_autotest);

    engine
        .push_log(
            "info",
            "system",
            format!("OpenStream TWS v{} started", env!("CARGO_PKG_VERSION")),
        )
        .await;

    let state = AppState {
        config: Arc::clone(&config),
        store,
        history,
        engine,
        feed,
        autotest,
        webhooks,
        admin_sessions: Arc::new(RwLock::new(HashMap::new())),
        login_limiter: Arc::new(LoginRateLimiter::new()),
    };

    let app = build_router(state);
    let addr = config.bind_addr();
    tracing::info!(%addr, "OpenStream TWS listening");

    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await?;

    Ok(())
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
    tracing::info!("Shutdown signal received");
}
