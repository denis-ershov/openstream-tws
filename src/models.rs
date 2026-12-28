use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::parser::ReleaseMetadata;
use crate::transport::AccessState;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackerConfig {
    pub id: u32,
    pub slug: String,
    pub name: String,
    pub enabled: bool,
    pub requires_auth: bool,
    pub mirrors: Vec<String>,
    pub proxy_url: Option<String>,
    #[serde(default)]
    pub allow_insecure_tls: bool,
    pub timeout_secs: u64,
    pub rate_limit_per_min: u32,
    /// Индивидуальный интервал опроса в Feed Engine (в секундах; None = глобальный `TWS_FEED_INTERVAL_SECS`).
    #[serde(default)]
    pub feed_interval_secs: Option<u64>,
    /// Опциональный внешний HTTP-шлюз транспорта (например, корпоративный или домашний шлюз).
    #[serde(default)]
    pub external_gateway_url: Option<String>,
    /// Опциональный Bearer/API токен для внешнего транспортного шлюза (зашифрован AES-256-GCM).
    #[serde(default)]
    pub external_gateway_token_enc: Option<String>,
    pub username: Option<String>,
    /// Хранится зашифрованным AES-256-GCM (`enc:v1:...`)
    pub password_enc: Option<String>,
    /// Ручной cookie-заголовок (хранится зашифрованным `enc:v1:...`)
    pub cookie_enc: Option<String>,
    /// Автоматически полученная сессия после login() или External Gateway (зашифрована `enc:v1:...`)
    pub session_cookie_enc: Option<String>,
    /// User-Agent, выданный внешним шлюзом вместе с cookie (например, `cf_clearance` привязан к UA)
    #[serde(default)]
    pub session_user_agent: Option<String>,
    pub session_updated_at: Option<DateTime<Utc>>,
}

impl TrackerConfig {
    pub fn has_credentials(&self) -> bool {
        self.username.is_some()
            || self.password_enc.is_some()
            || self.cookie_enc.is_some()
            || self.session_cookie_enc.is_some()
    }

    pub fn permitted_mirrors(&self) -> &[String] {
        if self.has_credentials() {
            &self.mirrors[..self.mirrors.len().min(1)]
        } else {
            &self.mirrors
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackerCapabilities {
    pub supports_imdb: bool,
    pub supports_movies: bool,
    pub supports_tv: bool,
    pub supports_anime: bool,
    pub encoding: String,
    pub declarative: bool,
}

impl Default for TrackerCapabilities {
    fn default() -> Self {
        Self {
            supports_imdb: false,
            supports_movies: true,
            supports_tv: true,
            supports_anime: true,
            encoding: "utf-8".to_string(),
            declarative: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackerPublicView {
    pub id: u32,
    pub slug: String,
    pub name: String,
    pub enabled: bool,
    pub requires_auth: bool,
    pub mirrors: Vec<String>,
    pub proxy_url: Option<String>,
    pub allow_insecure_tls: bool,
    pub timeout_secs: u64,
    pub rate_limit_per_min: u32,
    pub feed_interval_secs: Option<u64>,
    pub external_gateway_url: Option<String>,
    pub has_external_gateway_token: bool,
    pub gateway_status: &'static str,
    pub search_deadline_ms: u64,
    pub username: Option<String>,
    pub has_password: bool,
    pub has_cookie: bool,
    pub has_session: bool,
    pub session_updated_at: Option<DateTime<Utc>>,
    pub capabilities: TrackerCapabilities,
    pub health: TrackerHealthSnapshot,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TrackerHealthSnapshot {
    pub status: String, // "ok" | "degraded" | "circuit_open" | "disabled" | "unknown"
    #[serde(default)]
    pub access_state: AccessState,
    #[serde(default)]
    pub last_http_status: Option<u16>,
    pub last_ok_at: Option<DateTime<Utc>>,
    pub last_error_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    pub last_latency_ms: Option<u64>,
    #[serde(default)]
    pub avg_latency_ms: Option<u64>,
    pub consecutive_failures: u32,
    pub active_mirror: Option<String>,
    #[serde(default)]
    pub session_status: String, // "none" | "active" | "expired" | "manual_cookie"
    #[serde(default)]
    pub retry_after_secs: Option<u64>,
    #[serde(default)]
    pub total_requests: u64,
    #[serde(default)]
    pub total_failures: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiKeyRecord {
    pub id: String,
    pub name: String,
    /// Зашифрованный ключ (`enc:v1:...`); старые plaintext-значения автоматически мигрируются при загрузке.
    pub key: String,
    #[serde(default)]
    pub key_prefix: String,
    #[serde(default = "default_api_scopes")]
    pub scopes: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
}

pub fn default_api_scopes() -> Vec<String> {
    vec![
        "search".to_string(),
        "download".to_string(),
        "read_trackers".to_string(),
    ]
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiKeyPublicView {
    pub id: String,
    pub name: String,
    pub key_prefix: String,
    pub masked_key: String,
    pub scopes: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhookRecord {
    pub id: String,
    pub name: String,
    pub url: String,
    pub enabled: bool,
    #[serde(default)]
    pub events: Vec<String>,
    #[serde(default)]
    pub query_filter: Option<String>,
    /// HMAC-SHA256 секрет для подписи `X-TWS-Signature-256` (хранится зашифрованным `enc:v1:...`)
    #[serde(default)]
    pub secret_enc: Option<String>,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub last_delivery_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub last_status: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebhookPublicView {
    pub id: String,
    pub name: String,
    pub url: String,
    pub enabled: bool,
    pub events: Vec<String>,
    pub query_filter: Option<String>,
    pub has_secret: bool,
    pub created_at: DateTime<Utc>,
    pub last_delivery_at: Option<DateTime<Utc>>,
    pub last_status: Option<String>,
}

/// Настраиваемая конфигурация автоматического тестирования трекеров (сохраняется в `state.json`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AutoTestConfig {
    /// Включён ли фоновый планировщик автотеста
    pub enabled: bool,
    /// Интервал автотеста в минутах (`5..=1440`)
    pub interval_mins: u64,
    /// Режим проверки: `"search"` (реальный поисковый запрос) | `"diagnose"` (проверка зеркал + поиска + шлюза)
    pub mode: String,
    /// Тестовый поисковый запрос (для режима `"search"`)
    pub test_query: String,
    /// Проверять ли также выключенные трекеры
    pub include_disabled: bool,
    /// Автоматически запускать `relogin` при обнаружении `SessionExpired`
    pub auto_relogin_on_expired: bool,
    /// Автоматически отключать трекер после N последовательных провалов (`0` = не отключать)
    pub auto_disable_after_failures: u32,
    /// Выбранные ID трекеров (пустой список = все трекеры согласно `include_disabled`)
    #[serde(default)]
    pub tracker_ids: Vec<u32>,
}

impl Default for AutoTestConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            interval_mins: 30,
            mode: "search".to_string(),
            test_query: "2026".to_string(),
            include_disabled: false,
            auto_relogin_on_expired: true,
            auto_disable_after_failures: 0,
            tracker_ids: Vec::new(),
        }
    }
}

impl AutoTestConfig {
    pub fn sanitized(mut self) -> Self {
        self.interval_mins = self.interval_mins.clamp(5, 1440);
        self.mode = if self.mode.eq_ignore_ascii_case("diagnose") {
            "diagnose".to_string()
        } else {
            "search".to_string()
        };
        let q = self.test_query.trim();
        self.test_query = if q.is_empty() {
            "2026".to_string()
        } else {
            q.chars().take(120).collect()
        };
        self.auto_disable_after_failures = self.auto_disable_after_failures.min(20);
        self.tracker_ids.sort_unstable();
        self.tracker_ids.dedup();
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistedState {
    pub version: u32,
    pub trackers: Vec<TrackerConfig>,
    pub api_keys: Vec<ApiKeyRecord>,
    #[serde(default)]
    pub webhooks: Vec<WebhookRecord>,
    #[serde(default)]
    pub auto_test: Option<AutoTestConfig>,
}

#[derive(Debug, Clone)]
pub struct SearchRequest {
    pub query: String,
    pub imdb_id: Option<String>,
    #[allow(dead_code)]
    pub categories: Vec<u32>,
    pub indexer_ids: Option<Vec<u32>>,
    /// По умолчанию `false` — отключённые трекеры не участвуют даже при явной передаче `indexer_ids`.
    /// Устанавливается `true` только для админского теста конкретного трекера.
    pub include_disabled: bool,
    /// По умолчанию `false` — `bypass_cache` НЕ обходит cooldown/Circuit Breaker/429 backoff.
    /// Устанавливается `true` только для админского ручного теста (`POST /api/admin/trackers/{id}/test`).
    pub ignore_cooldown: bool,
    pub limit: usize,
    pub bypass_cache: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackerRelease {
    pub title: String,
    pub guid: String,
    pub info_url: Option<String>,
    pub download_target: Option<String>,
    pub magnet_url: Option<String>,
    pub info_hash: Option<String>,
    pub indexer: String,
    pub indexer_id: u32,
    pub size: Option<u64>,
    pub seeders: Option<u32>,
    pub leechers: Option<u32>,
    pub publish_date: Option<DateTime<Utc>>,
    pub categories: Vec<u32>,
    pub imdb_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProwlarrCategoryDto {
    pub id: u32,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProwlarrReleaseDto {
    pub title: String,
    pub guid: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub info_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download_grant: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub magnet_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub info_hash: Option<String>,
    pub indexer: String,
    pub indexer_id: u32,
    pub size: u64,
    pub seeders: u32,
    pub leechers: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub publish_date: Option<String>,
    pub protocol: String,
    pub categories: Vec<ProwlarrCategoryDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub imdb_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<ReleaseMetadata>,
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct GatewayStats {
    pub gateway_attempted: bool,
    pub gateway_succeeded: bool,
    pub gateway_latency_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrackerSearchDiagnostic {
    #[serde(default)]
    pub skipped: bool,
    pub indexer_id: u32,
    pub slug: String,
    pub name: String,
    pub ok: bool,
    pub access_state: AccessState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub http_status: Option<u16>,
    pub latency_ms: u64,
    pub count: usize,
    pub error: Option<String>,
    pub mirror: Option<String>,
    #[serde(default)]
    pub via_gateway: bool,
    #[serde(flatten)]
    pub gateway: GatewayStats,
    pub failure_stage: Option<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SearchOutcome {
    pub releases: Vec<TrackerRelease>,
    pub diagnostics: Vec<TrackerSearchDiagnostic>,
    pub from_cache: bool,
    pub partial: bool,
    pub total_latency_ms: u64,
}

#[derive(Debug, Clone)]
pub enum DownloadArtifact {
    Magnet(String),
    TorrentBytes { bytes: Vec<u8>, filename: String },
}

#[derive(Debug, Clone, Serialize)]
pub struct LogEntry {
    pub timestamp: DateTime<Utc>,
    pub level: String,
    pub target: String,
    pub message: String,
}
