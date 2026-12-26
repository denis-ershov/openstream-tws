mod api;
mod config;
mod crypto;
mod encoding;
mod engine;
mod models;
mod parser;
mod security;
mod storage;
mod trackers;

use std::collections::HashMap;
use std::sync::Arc;

use tokio::sync::RwLock;
use tracing_subscriber::EnvFilter;

use crate::api::{build_router, AppState};
use crate::config::AppConfig;
use crate::engine::SearchEngine;
use crate::security::LoginRateLimiter;
use crate::storage::StateStore;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let config = Arc::new(AppConfig::from_env());

    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new(format!("{},html5ever=error", config.log_level))),
        )
        .init();

    let store = Arc::new(StateStore::load_or_init(
        &config.data_dir,
        &config.master_key,
        config.initial_api_key.clone(),
        config.default_timeout_secs,
    )?);

    let engine = Arc::new(SearchEngine::new(Arc::clone(&store), config.cache_ttl_secs));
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
        engine,
        admin_sessions: Arc::new(RwLock::new(HashMap::new())),
        login_limiter: Arc::new(LoginRateLimiter::new()),
    };

    let app = build_router(state);
    let addr = config.bind_addr();
    tracing::info!(%addr, "OpenStream TWS listening");

    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    Ok(())
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
    tracing::info!("Shutdown signal received");
}
