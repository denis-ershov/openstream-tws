use std::net::SocketAddr;
use std::path::PathBuf;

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
    pub default_timeout_secs: u64,
    pub cookie_secure: bool,
    pub trust_proxy: bool,
    pub cors_origins: Vec<String>,
}

impl AppConfig {
    pub fn from_env() -> Self {
        let host = env_non_empty("TWS_HOST").unwrap_or_else(|| "0.0.0.0".to_string());
        let port = env_non_empty("TWS_PORT")
            .and_then(|v| v.parse::<u16>().ok())
            .unwrap_or(9117);
        let data_dir = PathBuf::from(env_non_empty("TWS_DATA_DIR").unwrap_or_else(|| "./data".to_string()));
        let log_level = env_non_empty("TWS_LOG_LEVEL").unwrap_or_else(|| "info".to_string());
        let public_url = env_non_empty("TWS_PUBLIC_URL").map(|v| v.trim_end_matches('/').to_string());
        let admin_user = env_non_empty("TWS_ADMIN_USER").unwrap_or_else(|| "admin".to_string());
        let admin_password = env_non_empty("TWS_ADMIN_PASSWORD").unwrap_or_else(|| "admin".to_string());
        let master_key_env = env_non_empty("TWS_MASTER_KEY");
        let master_key_is_default = match master_key_env.as_deref() {
            None => true,
            Some(v) => matches!(
                v,
                "change-this-master-key-in-production"
                    | "local-dev-master-key-openstream-tws"
                    | "changeme"
            ) || v.len() < 16,
        };
        let master_key = master_key_env
            .unwrap_or_else(|| format!("tws-fallback-key-{}-{}", admin_user, admin_password));
        let initial_api_key = env_non_empty("TWS_API_KEY");
        let cache_ttl_secs = env_non_empty("TWS_CACHE_TTL_SECS")
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(180);
        let default_timeout_secs = env_non_empty("TWS_DEFAULT_TIMEOUT_SECS")
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(12);
        let cookie_secure = env_non_empty("TWS_COOKIE_SECURE")
            .map(|v| matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
            .unwrap_or_else(|| {
                public_url
                    .as_deref()
                    .map(|u| u.starts_with("https://"))
                    .unwrap_or(false)
            });
        let trust_proxy = env_non_empty("TWS_TRUST_PROXY")
            .map(|v| matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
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
            default_timeout_secs,
            cookie_secure,
            trust_proxy,
            cors_origins,
        }
    }

    pub fn bind_addr(&self) -> SocketAddr {
        format!("{}:{}", self.host, self.port)
            .parse()
            .unwrap_or_else(|_| SocketAddr::from(([0, 0, 0, 0], self.port)))
    }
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
