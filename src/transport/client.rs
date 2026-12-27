use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::redirect::Policy as RedirectPolicy;
use reqwest::{Client, Proxy, Response};
use tokio::sync::RwLock;
use url::Url;

use crate::models::TrackerConfig;
use crate::security::{is_forbidden_host, is_forbidden_ip};
use crate::trackers::DEFAULT_UA;
use crate::transport::{AccessState, TransportError};

pub const MAX_TORRENT_BYTES: usize = 10 * 1024 * 1024;
pub const MAX_HTML_BYTES: usize = 8 * 1024 * 1024;
const MAX_REDIRECT_HOPS: usize = 5;

/// DNS-резолвер с защитой от SSRF и DNS rebinding:
/// отклоняет любые IP из loopback, RFC1918, link-local/metadata, CGNAT и ULA.
#[derive(Debug, Default)]
pub struct SafeDnsResolver;

impl Resolve for SafeDnsResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            if is_forbidden_host(&host) {
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!("SSRF blocked: forbidden host '{host}'"),
                ))
                    as Box<dyn std::error::Error + Send + Sync>);
            }

            let addrs: Vec<SocketAddr> =
                tokio::net::lookup_host((host.as_str(), 0)).await?.collect();

            if addrs.is_empty() {
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::AddrNotAvailable,
                    format!("DNS returned no addresses for '{host}'"),
                ))
                    as Box<dyn std::error::Error + Send + Sync>);
            }

            for addr in &addrs {
                if is_forbidden_ip(addr.ip()) {
                    return Err(Box::new(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        format!(
                            "SSRF blocked: host '{host}' resolved to private/local IP {}",
                            addr.ip()
                        ),
                    ))
                        as Box<dyn std::error::Error + Send + Sync>);
                }
            }

            let iter: Addrs = Box::new(addrs.into_iter());
            Ok(iter)
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ClientFingerprint {
    timeout_secs: u64,
    proxy_url: Option<String>,
    allow_insecure_tls: bool,
    mirrors: Vec<String>,
    authenticated: bool,
}

impl ClientFingerprint {
    fn from_tracker(cfg: &TrackerConfig) -> Self {
        Self {
            timeout_secs: cfg.timeout_secs.clamp(3, 60),
            proxy_url: cfg
                .proxy_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned),
            allow_insecure_tls: cfg.allow_insecure_tls,
            mirrors: cfg.mirrors.clone(),
            authenticated: cfg.has_credentials(),
        }
    }
}

struct PooledClients {
    fingerprint: ClientFingerprint,
    search_client: Client,
    download_client: Client,
}

/// Пул долгоживущих `reqwest::Client` по трекеру для переиспользования TCP/TLS-сессий
/// с double-checked locking при инициализации (без гонки создания дубликатов).
#[derive(Default)]
pub struct ClientPool {
    entries: RwLock<HashMap<u32, PooledClients>>,
}

impl ClientPool {
    pub fn new() -> Self {
        Self::default()
    }

    async fn get_or_init(&self, cfg: &TrackerConfig) -> anyhow::Result<(Client, Client)> {
        let fp = ClientFingerprint::from_tracker(cfg);
        {
            let guard = self.entries.read().await;
            if let Some(entry) = guard.get(&cfg.id)
                && entry.fingerprint == fp
            {
                return Ok((entry.search_client.clone(), entry.download_client.clone()));
            }
        }

        let mut guard = self.entries.write().await;
        // Double-checked locking: другой поток мог успеть инициализировать клиент до нас
        if let Some(entry) = guard.get(&cfg.id)
            && entry.fingerprint == fp
        {
            return Ok((entry.search_client.clone(), entry.download_client.clone()));
        }

        let search_client = build_search_client(cfg)?;
        let download_client = build_download_client(cfg)?;
        guard.insert(
            cfg.id,
            PooledClients {
                fingerprint: fp,
                search_client: search_client.clone(),
                download_client: download_client.clone(),
            },
        );
        Ok((search_client, download_client))
    }

    pub async fn search_client(&self, cfg: &TrackerConfig) -> anyhow::Result<Client> {
        Ok(self.get_or_init(cfg).await?.0)
    }

    pub async fn download_client(&self, cfg: &TrackerConfig) -> anyhow::Result<Client> {
        Ok(self.get_or_init(cfg).await?.1)
    }

    pub async fn evict(&self, tracker_id: u32) {
        self.entries.write().await.remove(&tracker_id);
    }
}

fn mirror_hosts(mirrors: &[String]) -> Vec<String> {
    mirrors
        .iter()
        .filter_map(|m| Url::parse(m).ok())
        .filter_map(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
        .collect()
}

pub fn host_matches_mirrors(host: &str, allowed_hosts: &[String]) -> bool {
    let target = host.to_ascii_lowercase();
    allowed_hosts
        .iter()
        .any(|allowed| target == *allowed || target.ends_with(&format!(".{allowed}")))
}

fn build_safe_search_redirect_policy(authenticated: bool) -> RedirectPolicy {
    RedirectPolicy::custom(move |attempt| {
        if attempt.previous().len() >= MAX_REDIRECT_HOPS {
            return attempt.error("Too many redirects");
        }
        let scheme = attempt.url().scheme().to_string();
        let host = attempt.url().host_str().map(ToOwned::to_owned);
        if scheme == "http"
            && attempt
                .previous()
                .last()
                .is_some_and(|url| url.scheme() == "https")
        {
            return attempt.error("Переход с HTTPS на HTTP запрещён");
        }
        if authenticated
            && attempt
                .previous()
                .first()
                .is_some_and(|url| url.origin() != attempt.url().origin())
        {
            return attempt.error("Смена источника при авторизации запрещена");
        }
        if scheme != "http" && scheme != "https" {
            return attempt.error(format!("Disallowed redirect scheme: {scheme}"));
        }
        match host {
            Some(h) if !is_forbidden_host(&h) => attempt.follow(),
            Some(h) => attempt.error(format!("SSRF blocked redirect to forbidden host: {h}")),
            None => attempt.error("Redirect URL missing host"),
        }
    })
}

fn build_safe_download_redirect_policy(
    allowed_hosts: Vec<String>,
    authenticated: bool,
) -> RedirectPolicy {
    RedirectPolicy::custom(move |attempt| {
        if attempt.previous().len() >= MAX_REDIRECT_HOPS {
            return attempt.error("Too many redirects");
        }
        let scheme = attempt.url().scheme().to_string();
        let host = attempt.url().host_str().map(ToOwned::to_owned);
        // Если трекер редиректит на magnet:, останавливаемся, чтобы default_download вернул Magnet
        if scheme == "magnet" {
            return attempt.stop();
        }
        if scheme == "http"
            && attempt
                .previous()
                .last()
                .is_some_and(|url| url.scheme() == "https")
        {
            return attempt.error("Переход с HTTPS на HTTP запрещён");
        }
        if authenticated
            && attempt
                .previous()
                .first()
                .is_some_and(|url| url.origin() != attempt.url().origin())
        {
            return attempt.error("Смена источника при авторизации запрещена");
        }
        if scheme != "http" && scheme != "https" {
            return attempt.error(format!("Disallowed download redirect scheme: {scheme}"));
        }
        let Some(h) = host else {
            return attempt.error("Download redirect URL missing host");
        };
        if is_forbidden_host(&h) {
            return attempt.error(format!(
                "SSRF blocked download redirect to forbidden host: {h}"
            ));
        }
        if !allowed_hosts.is_empty() && !host_matches_mirrors(&h, &allowed_hosts) {
            return attempt.error(format!(
                "SSRF blocked download redirect to untrusted host '{h}'"
            ));
        }
        attempt.follow()
    })
}

fn apply_common_builder(
    cfg: &TrackerConfig,
    redirect_policy: RedirectPolicy,
) -> anyhow::Result<Client> {
    let mut builder = Client::builder()
        .timeout(Duration::from_secs(cfg.timeout_secs.clamp(3, 60)))
        .connect_timeout(Duration::from_secs(8))
        .pool_max_idle_per_host(8)
        .pool_idle_timeout(Duration::from_secs(90))
        .redirect(redirect_policy)
        .user_agent(DEFAULT_UA);

    let has_proxy = cfg
        .proxy_url
        .as_deref()
        .map(str::trim)
        .is_some_and(|s| !s.is_empty());

    if let Some(proxy_raw) = cfg
        .proxy_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let proxy = Proxy::all(proxy_raw)?;
        builder = builder.proxy(proxy);
    }

    if !has_proxy {
        // В прямом режиме проверяем каждый DNS-ответ против локальных/приватных IP (защита от DNS rebinding).
        // В режиме внешнего прокси DNS-резолв целевых хостов выполняется самим прокси-сервером (см. docs/ARCHITECTURE.md).
        builder = builder.dns_resolver(Arc::new(SafeDnsResolver));
    }

    if cfg.allow_insecure_tls {
        builder = builder.danger_accept_invalid_certs(true);
    }

    Ok(builder.build()?)
}

pub fn build_search_client(cfg: &TrackerConfig) -> anyhow::Result<Client> {
    apply_common_builder(
        cfg,
        build_safe_search_redirect_policy(cfg.has_credentials()),
    )
}

pub fn build_download_client(cfg: &TrackerConfig) -> anyhow::Result<Client> {
    let hosts = mirror_hosts(&cfg.mirrors);
    apply_common_builder(
        cfg,
        build_safe_download_redirect_policy(hosts, cfg.has_credentials()),
    )
}

/// Потоковое чтение HTTP-тела с жёстким лимитом памяти (прерывается до аллокации большого буфера).
pub async fn read_body_limited(
    mut resp: Response,
    max_bytes: usize,
) -> Result<Vec<u8>, TransportError> {
    if let Some(len) = resp.content_length()
        && len as usize > max_bytes
    {
        return Err(TransportError::new(
            AccessState::ParseError,
            format!("Response Content-Length ({len} bytes) exceeds {max_bytes}-byte limit"),
        ));
    }

    let initial_cap = resp
        .content_length()
        .map(|l| (l as usize).min(max_bytes).min(256 * 1024))
        .unwrap_or(16 * 1024);
    let mut buf = Vec::with_capacity(initial_cap);

    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| TransportError::from_reqwest(&e))?
    {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return Err(TransportError::new(
                AccessState::ParseError,
                format!("Response body exceeded {max_bytes}-byte limit"),
            ));
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

/// Потоковое чтение первых `max_bytes` байт HTTP-ответа без ошибки при превышении.
/// Возвращает `(bytes, truncated)` — используется в диагностике и при разборе HTML-ошибок,
/// чтобы страницы больше лимита не превращались в пустую строку.
pub async fn read_body_prefix(
    mut resp: Response,
    max_bytes: usize,
) -> Result<(Vec<u8>, bool), TransportError> {
    let cap = max_bytes.min(256 * 1024);
    let mut buf = Vec::with_capacity(cap.min(32 * 1024));
    let mut truncated = false;

    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| TransportError::from_reqwest(&e))?
    {
        let remaining = max_bytes.saturating_sub(buf.len());
        if remaining == 0 {
            truncated = true;
            break;
        }
        if chunk.len() > remaining {
            buf.extend_from_slice(&chunk[..remaining]);
            truncated = true;
            break;
        }
        buf.extend_from_slice(&chunk);
    }
    Ok((buf, truncated))
}

/// Полная структурная и семантическая валидация `.torrent` файла (BEP-3 / BEP-52):
/// - корневой элемент — bencode-словарь (`d...e`) без лишнего хвоста;
/// - значение ключа `info` — bencode-словарь, содержащий:
///   - непустой `name`,
///   - `piece length > 0`,
///   - для BitTorrent v1: `pieces` (непустой, кратный 20 байтам) и `length > 0` или непустой `files`;
///   - для BitTorrent v2: `meta version == 2` и словарь `file tree`.
pub fn validate_bencode_torrent(bytes: &[u8]) -> bool {
    if bytes.len() < 16 || bytes[0] != b'd' {
        return false;
    }
    let mut pos = 1usize;
    let mut valid_info = false;

    while pos < bytes.len() {
        if bytes[pos] == b'e' {
            return valid_info && pos + 1 == bytes.len();
        }
        let Some(key) = parse_bencode_bytes(bytes, &mut pos) else {
            return false;
        };
        if key == b"info" {
            if !validate_info_dict(bytes, &mut pos) {
                return false;
            }
            valid_info = true;
        } else if !skip_bencode_value(bytes, &mut pos, 0) {
            return false;
        }
    }
    false
}

fn validate_info_dict(data: &[u8], pos: &mut usize) -> bool {
    if *pos >= data.len() || data[*pos] != b'd' {
        return false;
    }
    *pos += 1;

    let mut has_name = false;
    let mut piece_length_ok = false;
    let mut pieces_v1_ok = false;
    let mut has_v1_payload = false;
    let mut is_v2 = false;
    let mut has_file_tree = false;

    while *pos < data.len() {
        if data[*pos] == b'e' {
            *pos += 1;
            let v1_valid = pieces_v1_ok && has_v1_payload;
            let v2_valid = is_v2 && has_file_tree;
            return has_name && piece_length_ok && (v1_valid || v2_valid);
        }
        let Some(key) = parse_bencode_bytes(data, pos) else {
            return false;
        };
        match key {
            b"name" => {
                let Some(val) = parse_bencode_bytes(data, pos) else {
                    return false;
                };
                has_name = !val.is_empty();
            }
            b"piece length" => {
                let Some(val) = parse_bencode_int(data, pos) else {
                    return false;
                };
                piece_length_ok = val > 0;
            }
            b"pieces" => {
                let Some(val) = parse_bencode_bytes(data, pos) else {
                    return false;
                };
                pieces_v1_ok = !val.is_empty() && val.len().is_multiple_of(20);
            }
            b"length" => {
                let Some(val) = parse_bencode_int(data, pos) else {
                    return false;
                };
                if val > 0 {
                    has_v1_payload = true;
                }
            }
            b"files" => {
                if *pos >= data.len() || data[*pos] != b'l' {
                    return false;
                }
                let start = *pos;
                if !skip_bencode_value(data, pos, 1) {
                    return false;
                }
                // `le` (длина 2) = пустой список
                if *pos - start > 2 {
                    has_v1_payload = true;
                }
            }
            b"meta version" => {
                let Some(val) = parse_bencode_int(data, pos) else {
                    return false;
                };
                is_v2 = val == 2;
            }
            b"file tree" => {
                if *pos >= data.len() || data[*pos] != b'd' {
                    return false;
                }
                if !skip_bencode_value(data, pos, 1) {
                    return false;
                }
                has_file_tree = true;
            }
            _ => {
                if !skip_bencode_value(data, pos, 1) {
                    return false;
                }
            }
        }
    }
    false
}

fn parse_bencode_bytes<'a>(data: &'a [u8], pos: &mut usize) -> Option<&'a [u8]> {
    let start = *pos;
    if start >= data.len() || !data[start].is_ascii_digit() {
        return None;
    }
    while *pos < data.len() && data[*pos].is_ascii_digit() {
        *pos += 1;
    }
    if *pos >= data.len() || data[*pos] != b':' {
        return None;
    }
    let len_str = std::str::from_utf8(&data[start..*pos]).ok()?;
    let len: usize = len_str.parse().ok()?;
    *pos += 1; // ':'
    let end = pos.checked_add(len)?;
    if end > data.len() {
        return None;
    }
    let slice = &data[*pos..end];
    *pos = end;
    Some(slice)
}

fn parse_bencode_int(data: &[u8], pos: &mut usize) -> Option<i64> {
    if *pos >= data.len() || data[*pos] != b'i' {
        return None;
    }
    *pos += 1;
    let start = *pos;
    if *pos < data.len() && data[*pos] == b'-' {
        *pos += 1;
    }
    let digits_start = *pos;
    while *pos < data.len() && data[*pos].is_ascii_digit() {
        *pos += 1;
    }
    if *pos == digits_start || *pos >= data.len() || data[*pos] != b'e' {
        return None;
    }
    let raw = std::str::from_utf8(&data[start..*pos]).ok()?;
    if raw == "-0" || (raw.len() > 1 && raw.starts_with('0')) {
        return None;
    }
    let val = raw.parse::<i64>().ok()?;
    *pos += 1;
    Some(val)
}

fn skip_bencode_value(data: &[u8], pos: &mut usize, depth: usize) -> bool {
    if depth > 64 || *pos >= data.len() {
        return false;
    }
    match data[*pos] {
        b'i' => parse_bencode_int(data, pos).is_some(),
        b'l' => {
            *pos += 1;
            while *pos < data.len() {
                if data[*pos] == b'e' {
                    *pos += 1;
                    return true;
                }
                if !skip_bencode_value(data, pos, depth + 1) {
                    return false;
                }
            }
            false
        }
        b'd' => {
            *pos += 1;
            while *pos < data.len() {
                if data[*pos] == b'e' {
                    *pos += 1;
                    return true;
                }
                if parse_bencode_bytes(data, pos).is_none() {
                    return false;
                }
                if !skip_bencode_value(data, pos, depth + 1) {
                    return false;
                }
            }
            false
        }
        b'0'..=b'9' => parse_bencode_bytes(data, pos).is_some(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_bep3_v1_v2_torrent_and_rejects_semantically_invalid_ones() {
        // Валидный v1 single-file .torrent (20-байтный SHA-1 хэш в pieces)
        let valid_v1 = b"d8:announce14:http://a.b/ann4:infod6:lengthi1024e4:name4:test12:piece lengthi16384e6:pieces20:12345678901234567890ee";
        assert!(validate_bencode_torrent(valid_v1));

        // Валидный v2 .torrent (meta version = 2 + file tree)
        let valid_v2 = b"d4:infod9:file treed5:a.mkvd0:d6:lengthi100eeee12:meta versioni2e4:name4:test12:piece lengthi16384eee";
        assert!(validate_bencode_torrent(valid_v2));

        // `info` — строка, а не словарь
        assert!(!validate_bencode_torrent(b"d4:info5:helloe"));
        // `pieces` не кратно 20 байтам
        assert!(!validate_bencode_torrent(
            b"d4:infod6:lengthi1024e4:name4:test12:piece lengthi16384e6:pieces5:12345ee"
        ));
        // `piece length` = 0
        assert!(!validate_bencode_torrent(
            b"d4:infod6:lengthi1024e4:name4:test12:piece lengthi0e6:pieces20:12345678901234567890ee"
        ));
        // Отсутствуют length и files
        assert!(!validate_bencode_torrent(
            b"d4:infod4:name4:test12:piece lengthi16384e6:pieces20:12345678901234567890ee"
        ));
        // HTML-страница / мусор
        assert!(!validate_bencode_torrent(
            b"<!doctype html><html>denied</html>"
        ));
        assert!(!validate_bencode_torrent(b"d3:foo3:bare"));
    }

    #[test]
    fn matches_allowed_mirror_hosts_and_subdomains() {
        let hosts = vec!["rutor.info".to_string(), "rutracker.org".to_string()];
        assert!(host_matches_mirrors("rutor.info", &hosts));
        assert!(host_matches_mirrors("dl.rutracker.org", &hosts));
        assert!(!host_matches_mirrors("evil-rutor.info", &hosts));
        assert!(!host_matches_mirrors("127.0.0.1", &hosts));
    }

    #[tokio::test]
    async fn read_body_prefix_truncates_large_pages_without_dropping_body() {
        use axum::Router;
        use axum::routing::get;

        let big = format!("<html><body>{}</body></html>", "A".repeat(120 * 1024));
        let big_clone = big.clone();
        let app = Router::new().route("/big", get(move || async move { big_clone.clone() }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let resp = Client::new()
            .get(format!("http://{addr}/big"))
            .send()
            .await
            .unwrap();
        let (bytes, truncated) = read_body_prefix(resp, 64 * 1024).await.unwrap();
        assert!(truncated);
        assert_eq!(bytes.len(), 64 * 1024);
        assert!(String::from_utf8_lossy(&bytes).starts_with("<html><body>AAAA"));

        srv.abort();
    }
}
