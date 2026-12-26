use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use axum::http::header::{
    CACHE_CONTROL, CONTENT_SECURITY_POLICY, REFERRER_POLICY, X_CONTENT_TYPE_OPTIONS,
    X_FRAME_OPTIONS,
};
use axum::http::{HeaderMap, HeaderValue, Request};
use axum::middleware::Next;
use axum::response::Response;
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::sync::RwLock;
use url::Url;

use crate::config::AppConfig;
use crate::crypto::constant_time_eq;
use crate::models::TrackerConfig;

const LOGIN_WINDOW: Duration = Duration::from_secs(15 * 60);
const MAX_LOGIN_FAILURES: u32 = 5;

#[derive(Debug, Clone)]
struct LoginAttemptBucket {
    failures: u32,
    window_start: Instant,
    locked_until: Option<Instant>,
}

/// Защита `/api/admin/login` от перебора паролей по IP.
#[derive(Default)]
pub struct LoginRateLimiter {
    buckets: RwLock<HashMap<String, LoginAttemptBucket>>,
}

impl LoginRateLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Возвращает оставшееся время блокировки в секундах, если IP временно заблокирован.
    pub async fn check_locked(&self, ip: &str) -> Option<u64> {
        let now = Instant::now();
        let guard = self.buckets.read().await;
        if let Some(bucket) = guard.get(ip) {
            if let Some(until) = bucket.locked_until {
                if until > now {
                    return Some(until.duration_since(now).as_secs().max(1));
                }
            }
        }
        None
    }

    /// Фиксирует неудачную попытку входа. Возвращает `Some(retry_after_secs)` при достижении порога.
    pub async fn record_failure(&self, ip: &str) -> Option<u64> {
        let now = Instant::now();
        let mut guard = self.buckets.write().await;
        // Периодическая очистка старых записей (защита от роста памяти)
        if guard.len() > 2048 {
            guard.retain(|_, b| now.duration_since(b.window_start) < LOGIN_WINDOW * 2);
        }

        let entry = guard.entry(ip.to_string()).or_insert(LoginAttemptBucket {
            failures: 0,
            window_start: now,
            locked_until: None,
        });

        if now.duration_since(entry.window_start) > LOGIN_WINDOW {
            entry.failures = 0;
            entry.window_start = now;
            entry.locked_until = None;
        }

        entry.failures += 1;
        if entry.failures >= MAX_LOGIN_FAILURES {
            let until = now + LOGIN_WINDOW;
            entry.locked_until = Some(until);
            return Some(LOGIN_WINDOW.as_secs());
        }
        None
    }

    pub async fn reset(&self, ip: &str) {
        self.buckets.write().await.remove(ip);
    }
}

/// Безопасное сравнение секретов через SHA-256 + constant-time (без утечки длины).
pub fn constant_time_secret_eq(a: &str, b: &str) -> bool {
    let ha = Sha256::digest(a.as_bytes());
    let hb = Sha256::digest(b.as_bytes());
    constant_time_eq(&hex::encode(ha), &hex::encode(hb))
}

/// Извлечение клиентского IP для аудита и rate-limit.
pub fn extract_client_ip(headers: &HeaderMap, trust_proxy: bool) -> String {
    if trust_proxy {
        if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
            if let Some(first) = xff.split(',').next().map(str::trim).filter(|s| !s.is_empty()) {
                return first.to_string();
            }
        }
        if let Some(xri) = headers.get("x-real-ip").and_then(|v| v.to_str().ok()) {
            let trimmed = xri.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    "local".to_string()
}

/// Валидация URL зеркала трекера (защита от SSRF к loopback / link-local / private сетям).
pub fn validate_mirror_url(raw: &str) -> anyhow::Result<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    let parsed = Url::parse(trimmed).map_err(|_| anyhow::anyhow!("Некорректный URL зеркала: {trimmed}"))?;
    match parsed.scheme() {
        "http" | "https" => {}
        s => anyhow::bail!("Недопустимая схема зеркала '{s}' (разрешены только http/https)"),
    }
    let Some(host) = parsed.host_str() else {
        anyhow::bail!("В URL зеркала отсутствует хост: {trimmed}");
    };
    let host_lower = host.to_ascii_lowercase();
    if host_lower == "localhost"
        || host_lower.ends_with(".localhost")
        || host_lower.ends_with(".local")
        || host_lower.ends_with(".internal")
    {
        anyhow::bail!("Локальные хосты запрещены для зеркал трекеров: {host}");
    }
    if let Ok(ip) = host.trim_matches(&['[', ']'][..]).parse::<IpAddr>() {
        if is_forbidden_ip(ip) {
            anyhow::bail!("Внутренние и loopback IP-адреса запрещены для зеркал: {ip}");
        }
    }
    Ok(trimmed.to_string())
}

/// Валидация URL прокси (`http`, `https`, `socks5`, `socks5h`).
pub fn validate_proxy_url(raw: &str) -> anyhow::Result<String> {
    let trimmed = raw.trim();
    let parsed = Url::parse(trimmed).map_err(|_| anyhow::anyhow!("Некорректный URL прокси"))?;
    match parsed.scheme() {
        "http" | "https" | "socks5" | "socks5h" => Ok(trimmed.to_string()),
        s => anyhow::bail!("Недопустимая схема прокси '{s}' (разрешены http, https, socks5, socks5h)"),
    }
}

fn is_forbidden_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_unspecified()
                || (v4.octets()[0] == 100 && (v4.octets()[1] & 0b1100_0000) == 64) // CGNAT 100.64.0.0/10
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || ((v6.segments()[0] & 0xfe00) == 0xfc00) // ULA fc00::/7
                || ((v6.segments()[0] & 0xffc0) == 0xfe80) // link-local fe80::/10
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SecurityWarning {
    pub code: String,
    pub severity: String, // "high" | "medium" | "low"
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SecurityPosture {
    pub grade: String, // "good" | "warn" | "risk"
    pub warnings: Vec<SecurityWarning>,
    pub active_sessions: usize,
    pub csrf_protection: bool,
    pub login_rate_limit: bool,
    pub encrypted_secrets: bool,
    pub secure_cookies: bool,
}

pub fn evaluate_security_posture(
    config: &AppConfig,
    trackers: &[TrackerConfig],
    active_sessions: usize,
    is_https: bool,
) -> SecurityPosture {
    let mut warnings = Vec::new();

    if matches!(
        config.admin_password.as_str(),
        "admin" | "password" | "changeme" | "123456" | "change-me-strong-password"
    ) || config.admin_password.len() < 8
    {
        warnings.push(SecurityWarning {
            code: "weak_admin_password".to_string(),
            severity: "high".to_string(),
        });
    }

    if config.master_key_is_default {
        warnings.push(SecurityWarning {
            code: "default_master_key".to_string(),
            severity: "high".to_string(),
        });
    }

    if !is_https && !config.cookie_secure {
        warnings.push(SecurityWarning {
            code: "insecure_http_transport".to_string(),
            severity: "medium".to_string(),
        });
    }

    if trackers.iter().any(|t| t.enabled && t.allow_insecure_tls) {
        warnings.push(SecurityWarning {
            code: "tracker_insecure_tls".to_string(),
            severity: "low".to_string(),
        });
    }

    let grade = if warnings.iter().any(|w| w.severity == "high") {
        "risk"
    } else if !warnings.is_empty() {
        "warn"
    } else {
        "good"
    };

    SecurityPosture {
        grade: grade.to_string(),
        warnings,
        active_sessions,
        csrf_protection: true,
        login_rate_limit: true,
        encrypted_secrets: true,
        secure_cookies: config.cookie_secure || is_https,
    }
}

/// HTTP Security Headers middleware.
pub async fn security_headers_middleware(req: Request<axum::body::Body>, next: Next) -> Response {
    let path = req.uri().path().to_string();
    let mut resp = next.run(req).await;
    let headers = resp.headers_mut();

    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    headers.insert(
        axum::http::header::HeaderName::from_static("permissions-policy"),
        HeaderValue::from_static("camera=(), microphone=(), geolocation=()"),
    );
    headers.insert(
        CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'self'; form-action 'self'",
        ),
    );
    if path.starts_with("/api/") || path.starts_with("/torznab/") {
        headers.insert(
            CACHE_CONTROL,
            HeaderValue::from_static("no-store, no-cache, must-revalidate"),
        );
    }

    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_ssrf_mirror_urls() {
        assert!(validate_mirror_url("https://rutor.info").is_ok());
        assert!(validate_mirror_url("http://127.0.0.1:8080").is_err());
        assert!(validate_mirror_url("http://169.254.169.254/latest/meta-data").is_err());
        assert!(validate_mirror_url("http://localhost:3000").is_err());
        assert!(validate_mirror_url("http://192.168.1.1").is_err());
        assert!(validate_mirror_url("file:///etc/passwd").is_err());
    }

    #[tokio::test]
    async fn login_rate_limiter_locks_after_five_failures() {
        let rl = LoginRateLimiter::new();
        for _ in 0..4 {
            assert!(rl.record_failure("1.2.3.4").await.is_none());
            assert!(rl.check_locked("1.2.3.4").await.is_none());
        }
        assert!(rl.record_failure("1.2.3.4").await.is_some());
        assert!(rl.check_locked("1.2.3.4").await.is_some());
        rl.reset("1.2.3.4").await;
        assert!(rl.check_locked("1.2.3.4").await.is_none());
    }
}
