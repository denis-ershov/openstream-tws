use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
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

/// Компактная подсеть IP/CIDR (без внешних зависимостей) для `TWS_TRUSTED_PROXIES`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IpNet {
    addr: IpAddr,
    prefix: u8,
}

impl IpNet {
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if let Some((ip_part, prefix_part)) = trimmed.split_once('/') {
            let addr: IpAddr = ip_part.trim().parse().ok()?;
            let max_bits = match addr {
                IpAddr::V4(_) => 32,
                IpAddr::V6(_) => 128,
            };
            let prefix: u8 = prefix_part.trim().parse().ok()?;
            if prefix > max_bits {
                return None;
            }
            Some(Self { addr, prefix })
        } else {
            let addr: IpAddr = trimmed.parse().ok()?;
            let prefix = match addr {
                IpAddr::V4(_) => 32,
                IpAddr::V6(_) => 128,
            };
            Some(Self { addr, prefix })
        }
    }

    pub fn contains(&self, candidate: IpAddr) -> bool {
        match (self.addr, candidate) {
            (IpAddr::V4(net), IpAddr::V4(ip)) => {
                if self.prefix == 0 {
                    return true;
                }
                let mask = u32::MAX
                    .checked_shl(32 - u32::from(self.prefix))
                    .unwrap_or(0);
                (u32::from(net) & mask) == (u32::from(ip) & mask)
            }
            (IpAddr::V6(net), IpAddr::V6(ip)) => {
                if self.prefix == 0 {
                    return true;
                }
                let mask = u128::MAX
                    .checked_shl(128 - u32::from(self.prefix))
                    .unwrap_or(0);
                (u128::from(net) & mask) == (u128::from(ip) & mask)
            }
            _ => false,
        }
    }
}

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
        if let Some(bucket) = guard.get(ip)
            && let Some(until) = bucket.locked_until
            && until > now
        {
            return Some(until.duration_since(now).as_secs().max(1));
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

/// Извлечение клиентского IP с учётом доверия к прокси (`peer_ip` проверяется через `config.is_trusted_proxy_peer`).
pub fn extract_client_ip(
    headers: &HeaderMap,
    peer_ip: Option<IpAddr>,
    config: &AppConfig,
) -> String {
    let trust_forwarded = peer_ip
        .map(|ip| config.is_trusted_proxy_peer(ip))
        .unwrap_or(config.trust_proxy);

    if trust_forwarded {
        // Cloudflare / reverse proxy реальный IP
        if let Some(cf) = headers
            .get("cf-connecting-ip")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .and_then(|s| s.parse::<IpAddr>().ok())
        {
            return cf.to_string();
        }
        if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
            // Идём справа налево и берём первый недоверенный валидный IP, чтобы клиент не мог подменить левую часть заголовка
            let ips: Vec<IpAddr> = xff
                .split(',')
                .map(str::trim)
                .filter_map(|s| s.parse::<IpAddr>().ok())
                .collect();
            if let Some(client) = ips
                .iter()
                .rev()
                .find(|ip| !config.is_trusted_proxy_peer(**ip))
            {
                return client.to_string();
            }
            if let Some(first) = ips.first() {
                return first.to_string();
            }
        }
        if let Some(xri) = headers
            .get("x-real-ip")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .and_then(|s| s.parse::<IpAddr>().ok())
        {
            return xri.to_string();
        }
    }
    peer_ip
        .map(|ip| ip.to_string())
        .unwrap_or_else(|| "local".to_string())
}

/// Проверяет, является ли хост запрещённым локальным/внутренним именем или IP.
pub fn is_forbidden_host(host: &str) -> bool {
    let host_lower = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if host_lower.is_empty()
        || host_lower == "localhost"
        || host_lower.ends_with(".localhost")
        || host_lower.ends_with(".local")
        || host_lower.ends_with(".internal")
        || host_lower == "metadata.google.internal"
    {
        return true;
    }
    if let Ok(ip) = host_lower.trim_matches(&['[', ']'][..]).parse::<IpAddr>() {
        return is_forbidden_ip(ip);
    }
    false
}

/// Валидация URL зеркала трекера (защита от SSRF к loopback / link-local / private сетям).
pub fn validate_mirror_url(raw: &str) -> anyhow::Result<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    let parsed =
        Url::parse(trimmed).map_err(|_| anyhow::anyhow!("Некорректный URL зеркала: {trimmed}"))?;
    match parsed.scheme() {
        "http" | "https" => {}
        s => anyhow::bail!("Недопустимая схема зеркала '{s}' (разрешены только http/https)"),
    }
    let Some(host) = parsed.host_str() else {
        anyhow::bail!("В URL зеркала отсутствует хост: {trimmed}");
    };
    if is_forbidden_host(host) {
        anyhow::bail!("Локальные и внутренние хосты/IP запрещены для зеркал трекеров: {host}");
    }
    Ok(trimmed.to_string())
}

/// Валидация URL прокси (`http`, `https`, `socks5`, `socks5h`).
/// Разрешает локальные/Docker sidecar-прокси (напр. Gluetun), но блокирует cloud metadata / link-local адреса.
pub fn validate_proxy_url(raw: &str) -> anyhow::Result<String> {
    let trimmed = raw.trim();
    let parsed = Url::parse(trimmed).map_err(|_| anyhow::anyhow!("Некорректный URL прокси"))?;
    match parsed.scheme() {
        "http" | "https" | "socks5" | "socks5h" => {}
        s => anyhow::bail!(
            "Недопустимая схема прокси '{s}' (разрешены http, https, socks5, socks5h)"
        ),
    }
    let Some(host) = parsed.host_str() else {
        anyhow::bail!("В URL прокси отсутствует хост");
    };
    let host_lower = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if host_lower == "metadata.google.internal" || host_lower == "metadata.goog" {
        anyhow::bail!("Запрещённый metadata-хост в URL прокси: {host}");
    }
    if let Ok(ip) = host_lower.trim_matches(&['[', ']'][..]).parse::<IpAddr>() {
        let is_link_local = match ip {
            IpAddr::V4(v4) => v4.is_link_local() || v4.is_unspecified() || v4.is_broadcast(),
            IpAddr::V6(v6) => {
                v6.is_unspecified()
                    || ((v6.segments()[0] & 0xffc0) == 0xfe80)
                    || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_link_local())
            }
        };
        if is_link_local {
            anyhow::bail!("Link-local / metadata IP запрещён в URL прокси: {ip}");
        }
    }
    Ok(trimmed.to_string())
}

/// Один фильтр для IP в URL и всех адресов, полученных при подключении.
pub(crate) fn is_internal_gateway_ip(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => v4.is_private() || v4.is_loopback(),
        // Адрес метаданных EC2 также входит в диапазон ULA.
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || (v6.is_unique_local() && v6.segments() != [0xfd00, 0xec2, 0, 0, 0, 0, 0, 0x254])
        }
    }
}

/// Проверяет формат адреса. Доверие определяет только GatewayPolicy.
pub fn validate_gateway_url(raw: &str) -> anyhow::Result<String> {
    let raw = raw.trim();
    let invalid = "Недопустимый URL внутреннего шлюза";
    anyhow::ensure!(
        !raw.contains(['\\', '@', '%'])
            && !raw.chars().any(|c| c.is_control() || c.is_whitespace()),
        invalid
    );
    let parsed = Url::parse(raw).map_err(|_| anyhow::anyhow!(invalid))?;
    let authority = raw
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or_default();
    anyhow::ensure!(
        matches!(parsed.scheme(), "http" | "https")
            && !authority.is_empty()
            && !authority.starts_with('/')
            && parsed.port() != Some(0)
            && parsed.query().is_none()
            && parsed.fragment().is_none()
            && !authority.split('/').any(|p| matches!(p, "." | "..")),
        invalid
    );
    let host = parsed.host_str().ok_or_else(|| anyhow::anyhow!(invalid))?;
    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
        anyhow::ensure!(is_internal_gateway_ip(ip), invalid);
    } else {
        anyhow::ensure!(
            !host.contains('.')
                && !host.starts_with('-')
                && !host.ends_with('-')
                && host.len() <= 63
                && host
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'),
            invalid
        );
    }
    Ok(parsed.as_str().trim_end_matches('/').to_owned())
}

/// Список задаёт оператор при запуске. Настройки трекера не могут расширить его.
#[derive(Clone, Debug, Default)]
pub struct GatewayPolicy(std::sync::Arc<std::collections::HashSet<String>>);

impl GatewayPolicy {
    pub fn parse(raw: &str) -> anyhow::Result<Self> {
        if raw.trim().is_empty() {
            return Ok(Self::default());
        }
        let urls = raw
            .split(',')
            .map(validate_gateway_url)
            .collect::<anyhow::Result<_>>()?;
        Ok(Self(std::sync::Arc::new(urls)))
    }

    pub fn authorize(&self, raw: &str) -> anyhow::Result<String> {
        let url = validate_gateway_url(raw)?;
        anyhow::ensure!(
            self.0.contains(&url),
            "Шлюз не разрешён в TWS_TRUSTED_GATEWAY_URLS"
        );
        Ok(url)
    }
}

pub fn is_private_or_loopback_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return mapped.is_loopback() || mapped.is_private() || mapped.is_link_local();
            }
            v6.is_loopback()
                || ((v6.segments()[0] & 0xfe00) == 0xfc00)
                || ((v6.segments()[0] & 0xffc0) == 0xfe80)
        }
    }
}

pub fn is_forbidden_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_forbidden_v4(v4),
        IpAddr::V6(v6) => is_forbidden_v6(v6),
    }
}

fn is_forbidden_v4(v4: Ipv4Addr) -> bool {
    let oct = v4.octets();
    v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_broadcast()
        || v4.is_unspecified()
        || v4.is_multicast()
        || v4.is_documentation()
        || (oct[0] == 0) // 0.0.0.0/8
        || (oct[0] == 100 && (oct[1] & 0b1100_0000) == 64) // CGNAT 100.64.0.0/10
        || (oct[0] == 198 && (oct[1] == 18 || oct[1] == 19)) // Benchmark 198.18.0.0/15
}

fn is_forbidden_v6(v6: Ipv6Addr) -> bool {
    if let Some(mapped) = v6.to_ipv4_mapped() {
        return is_forbidden_v4(mapped);
    }
    v6.is_loopback()
        || v6.is_unspecified()
        || v6.is_multicast()
        || ((v6.segments()[0] & 0xfe00) == 0xfc00) // ULA fc00::/7
        || ((v6.segments()[0] & 0xffc0) == 0xfe80) // link-local fe80::/10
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

    if config.admin_password_is_weak() {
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
    if path.starts_with("/api/")
        || path.starts_with("/torznab/")
        || path.ends_with("/download")
        || path == "/mcp"
    {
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
        assert!(validate_mirror_url("http://[::ffff:127.0.0.1]").is_err());
        assert!(validate_mirror_url("http://metadata.google.internal").is_err());
        assert!(validate_mirror_url("file:///etc/passwd").is_err());
    }

    #[test]
    fn validates_proxy_urls_allowing_sidecar_and_blocking_metadata() {
        assert!(validate_proxy_url("socks5h://gluetun:1080").is_ok());
        assert!(validate_proxy_url("http://127.0.0.1:8888").is_ok());
        assert!(validate_proxy_url("http://169.254.169.254:80").is_err());
        assert!(validate_proxy_url("http://metadata.google.internal:80").is_err());
        assert!(validate_proxy_url("ftp://proxy.local:21").is_err());
    }

    #[test]
    fn gateway_policy_requires_an_explicit_endpoint() {
        let raw = "http://gateway:8191/v1";
        assert!(GatewayPolicy::default().authorize(raw).is_err());
        let policy = GatewayPolicy::parse("http://GATEWAY:8191/v1/, https://[::1]:443/v1").unwrap();
        assert_eq!(policy.authorize(raw).unwrap(), raw);
        assert!(policy.authorize("https://[::1]/v1").is_ok());
        for url in [
            "http://other:8191/v1",
            "http://gateway:8191/v2",
            "http://gateway/v1",
            "https://gateway:8191/v1",
            "http://10.1.2.3/v1",
        ] {
            assert!(policy.authorize(url).is_err());
            assert!(GatewayPolicy::parse(url).is_ok());
        }
        for url in [
            "http://user:secret@gateway",
            "https://gw.example.com",
            "http://8.8.8.8",
            "http://169.254.169.254",
            "http://[::ffff:169.254.169.254]",
            "http://[fe80::1]",
            "http://[fd00:ec2::254]",
            "http://gateway:0",
            "http://gateway?secret",
            "http://gateway#secret",
            "http://gateway/a/../b",
            "file:///tmp",
            "",
        ] {
            let err = GatewayPolicy::parse(&format!("{raw},{url}")).unwrap_err();
            assert!(!err.to_string().contains("secret"));
        }
    }

    #[test]
    fn parses_ip_nets_correctly() {
        let net = IpNet::parse("172.16.0.0/12").unwrap();
        assert!(net.contains("172.18.0.5".parse().unwrap()));
        assert!(!net.contains("172.32.0.1".parse().unwrap()));

        let single = IpNet::parse("127.0.0.1").unwrap();
        assert!(single.contains("127.0.0.1".parse().unwrap()));
        assert!(!single.contains("127.0.0.2".parse().unwrap()));
    }

    #[test]
    fn ignores_spoofed_xff_from_untrusted_peer() {
        let mut cfg = AppConfig::from_env();
        cfg.trust_proxy = true;
        cfg.trusted_proxies = vec![IpNet::parse("172.16.0.0/12").unwrap()];

        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", HeaderValue::from_static("1.2.3.4"));

        // Публичный клиент напрямую — XFF игнорируется
        let peer_pub: IpAddr = "203.0.113.5".parse().unwrap();
        assert_eq!(
            extract_client_ip(&headers, Some(peer_pub), &cfg),
            "203.0.113.5"
        );

        // Запрос пришёл от доверенного прокси — берём XFF
        let peer_proxy: IpAddr = "172.18.0.10".parse().unwrap();
        assert_eq!(
            extract_client_ip(&headers, Some(peer_proxy), &cfg),
            "1.2.3.4"
        );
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
