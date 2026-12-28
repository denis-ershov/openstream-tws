use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;

use crate::security::IpNet;

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub host: String,
    pub port: u16,
    pub data_dir: PathBuf,
    pub log_level: String,
    pub public_url: Option<String>,
    pub admin_user: String,
    pub admin_password: String,
    pub master_key: String,
    pub master_key_is_default: bool,
    pub initial_api_key: Option<String>,
    pub cache_ttl_secs: u64,
    pub cache_max_bytes: u64,
    pub default_timeout_secs: u64,
    pub search_deadline_ms: u64,
    pub search_max_concurrency: usize,
    /// Интервал автономного опроса Tracker Feed Engine в секундах (`0` = выключен по умолчанию, только по запросу).
    pub feed_interval_secs: u64,
    /// Дефолтные настройки автотеста трекеров (перекрываются настройками из `state.json`, заданными в админке).
    pub autotest_enabled: bool,
    pub autotest_interval_mins: u64,
    pub autotest_query: String,
    pub cookie_secure: bool,
    pub trust_proxy: bool,
    pub trusted_proxies: Vec<IpNet>,
    pub production_mode: bool,
    pub allow_insecure_defaults: bool,
    pub cors_origins: Vec<String>,
}

const WEAK_PASSWORDS: &[&str] = &[
    "admin",
    "password",
    "changeme",
    "123456",
    "change-me-strong-password",
];

const DEFAULT_MASTER_KEYS: &[&str] = &[
    "change-this-master-key-in-production",
    "change-me-32-char-master-encryption-key",
    "local-dev-master-key-openstream-tws",
    "changeme",
];

impl AppConfig {
    pub fn from_env() -> Self {
        let host = env_non_empty("TWS_HOST").unwrap_or_else(|| "0.0.0.0".to_string());
        let port = env_non_empty("TWS_PORT")
            .and_then(|v| v.parse::<u16>().ok())
            .unwrap_or(9117);
        let data_dir =
            PathBuf::from(env_non_empty("TWS_DATA_DIR").unwrap_or_else(|| "./data".to_string()));
        let log_level = env_non_empty("TWS_LOG_LEVEL").unwrap_or_else(|| "info".to_string());
        let public_url =
            env_non_empty("TWS_PUBLIC_URL").map(|v| v.trim_end_matches('/').to_string());
        let admin_user = env_non_empty("TWS_ADMIN_USER").unwrap_or_else(|| "admin".to_string());
        let admin_password =
            env_non_empty("TWS_ADMIN_PASSWORD").unwrap_or_else(|| "admin".to_string());
        let master_key_env = env_non_empty("TWS_MASTER_KEY");
        let master_key_is_default = match master_key_env.as_deref() {
            None => true,
            Some(v) => DEFAULT_MASTER_KEYS.contains(&v) || v.len() < 16,
        };
        let master_key = master_key_env
            .unwrap_or_else(|| format!("tws-fallback-key-{}-{}", admin_user, admin_password));
        let initial_api_key = env_non_empty("TWS_API_KEY");
        let cache_ttl_secs = env_non_empty("TWS_CACHE_TTL_SECS")
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(180);
        let cache_max_bytes = env_non_empty("TWS_CACHE_MAX_MB")
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(16)
            .clamp(2, 256)
            * 1024
            * 1024;
        let default_timeout_secs = env_non_empty("TWS_DEFAULT_TIMEOUT_SECS")
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(12)
            .clamp(3, 60);
        let search_deadline_ms = env_non_empty("TWS_SEARCH_DEADLINE_MS")
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(15_000)
            .clamp(2_000, 60_000);
        let search_max_concurrency = env_non_empty("TWS_SEARCH_MAX_CONCURRENCY")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(8)
            .clamp(1, 32);
        let feed_interval_secs = env_non_empty("TWS_FEED_INTERVAL_SECS")
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        let autotest_enabled = env_non_empty("TWS_AUTOTEST_ENABLED")
            .map(|v| is_truthy(&v))
            .unwrap_or(false);
        let autotest_interval_mins = env_non_empty("TWS_AUTOTEST_INTERVAL_MINS")
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(30)
            .clamp(5, 1440);
        let autotest_query =
            env_non_empty("TWS_AUTOTEST_QUERY").unwrap_or_else(|| "2026".to_string());
        let cookie_secure = env_non_empty("TWS_COOKIE_SECURE")
            .map(|v| is_truthy(&v))
            .unwrap_or_else(|| {
                public_url
                    .as_deref()
                    .map(|u| u.starts_with("https://"))
                    .unwrap_or(false)
            });
        let trust_proxy = env_non_empty("TWS_TRUST_PROXY")
            .map(|v| is_truthy(&v))
            .unwrap_or(false);
        let trusted_proxies = env_non_empty("TWS_TRUSTED_PROXIES")
            .map(|raw| {
                raw.split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .filter_map(IpNet::parse)
                    .collect()
            })
            .unwrap_or_default();

        let env_name = env_non_empty("TWS_ENV").map(|v| v.to_ascii_lowercase());
        let production_mode = match env_name.as_deref() {
            Some("production" | "prod") => true,
            Some("development" | "dev" | "test" | "local") => false,
            _ => cookie_secure,
        };
        let allow_insecure_defaults = env_non_empty("TWS_ALLOW_INSECURE_DEFAULTS")
            .map(|v| is_truthy(&v))
            .unwrap_or(false);

        let cors_origins = env_non_empty("TWS_CORS_ORIGINS")
            .map(|raw| {
                raw.split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned)
                    .collect()
            })
            .unwrap_or_default();

        Self {
            host,
            port,
            data_dir,
            log_level,
            public_url,
            admin_user,
            admin_password,
            master_key,
            master_key_is_default,
            initial_api_key,
            cache_ttl_secs,
            cache_max_bytes,
            default_timeout_secs,
            search_deadline_ms,
            search_max_concurrency,
            feed_interval_secs,
            autotest_enabled,
            autotest_interval_mins,
            autotest_query,
            cookie_secure,
            trust_proxy,
            trusted_proxies,
            production_mode,
            allow_insecure_defaults,
            cors_origins,
        }
    }

    pub fn admin_password_is_weak(&self) -> bool {
        WEAK_PASSWORDS.contains(&self.admin_password.as_str()) || self.admin_password.len() < 8
    }

    /// Проверяет безопасность конфигурации перед запуском в production-режиме.
    pub fn validate_startup(&self) -> anyhow::Result<()> {
        if let Some(raw) = &self.public_url {
            let url = url::Url::parse(raw)?;
            anyhow::ensure!(
                matches!(url.scheme(), "http" | "https")
                    && url.host_str().is_some()
                    && url.username().is_empty()
                    && url.password().is_none()
                    && url.query().is_none()
                    && url.fragment().is_none(),
                "Недопустимый TWS_PUBLIC_URL"
            );
        }
        if !self.production_mode || self.allow_insecure_defaults {
            return Ok(());
        }
        let mut issues = Vec::new();
        if self.admin_password_is_weak() {
            issues.push("TWS_ADMIN_PASSWORD is weak or default (set a strong password >= 8 chars)");
        }
        if self.master_key_is_default {
            issues.push("TWS_MASTER_KEY is default or too short (set a unique secret >= 16 chars)");
        }
        if !issues.is_empty() {
            anyhow::bail!(
                "Refusing to start in production mode with insecure defaults: {}. \
                 Set strong secrets or TWS_ENV=development for local runs.",
                issues.join("; ")
            );
        }
        Ok(())
    }

    /// Проверяет, доверяем ли мы заголовкам `X-Forwarded-*` от данного TCP peer IP.
    pub fn is_trusted_proxy_peer(&self, peer_ip: IpAddr) -> bool {
        if !self.trust_proxy {
            return false;
        }
        if !self.trusted_proxies.is_empty() {
            return self.trusted_proxies.iter().any(|net| net.contains(peer_ip));
        }
        // Если явный список TWS_TRUSTED_PROXIES не задан, доверяем только локальным/приватным прокси
        crate::security::is_private_or_loopback_ip(peer_ip)
    }

    pub fn bind_addr(&self) -> SocketAddr {
        format!("{}:{}", self.host, self.port)
            .parse()
            .unwrap_or_else(|_| SocketAddr::from(([0, 0, 0, 0], self.port)))
    }
}

fn is_truthy(val: &str) -> bool {
    matches!(val.to_ascii_lowercase().as_str(), "1" | "true" | "yes")
}

fn env_non_empty(key: &str) -> Option<String> {
    std::env::var(key).ok().and_then(|v| {
        let trimmed = v.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_config() -> AppConfig {
        AppConfig {
            host: "127.0.0.1".to_string(),
            port: 9117,
            data_dir: PathBuf::from("./data"),
            log_level: "info".to_string(),
            public_url: None,
            admin_user: "admin".to_string(),
            admin_password: "admin".to_string(),
            master_key: "change-me-32-char-master-encryption-key".to_string(),
            master_key_is_default: true,
            initial_api_key: None,
            cache_ttl_secs: 180,
            cache_max_bytes: 16 * 1024 * 1024,
            default_timeout_secs: 12,
            search_deadline_ms: 15_000,
            search_max_concurrency: 8,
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
        }
    }

    #[test]
    fn refuses_insecure_defaults_in_production_mode() {
        let mut cfg = sample_config();
        cfg.production_mode = true;
        assert!(cfg.validate_startup().is_err());

        cfg.admin_password = "Str0ng!UniquePassword2026".to_string();
        assert!(cfg.validate_startup().is_err());

        cfg.master_key = "a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4".to_string();
        cfg.master_key_is_default = false;
        assert!(cfg.validate_startup().is_ok());
    }

    #[test]
    fn allows_dev_defaults_when_not_production() {
        let cfg = sample_config();
        assert!(cfg.validate_startup().is_ok());
    }

    #[test]
    fn validates_trusted_proxy_peers() {
        let mut cfg = sample_config();
        cfg.trust_proxy = true;
        // Без явного списка доверяем только private/loopback
        assert!(cfg.is_trusted_proxy_peer("127.0.0.1".parse().unwrap()));
        assert!(cfg.is_trusted_proxy_peer("172.18.0.2".parse().unwrap()));
        assert!(!cfg.is_trusted_proxy_peer("8.8.8.8".parse().unwrap()));

        // С явным списком — только по списку
        cfg.trusted_proxies = vec![IpNet::parse("10.0.0.0/8").unwrap()];
        assert!(cfg.is_trusted_proxy_peer("10.2.3.4".parse().unwrap()));
        assert!(!cfg.is_trusted_proxy_peer("172.18.0.2".parse().unwrap()));
    }
}
