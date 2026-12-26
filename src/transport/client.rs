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
                )) as Box<dyn std::error::Error + Send + Sync>);
            }

            let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0))
                .await?
                .collect();

            if addrs.is_empty() {
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::AddrNotAvailable,
                    format!("DNS returned no addresses for '{host}'"),
                )) as Box<dyn std::error::Error + Send + Sync>);
            }

            for addr in &addrs {
                if is_forbidden_ip(addr.ip()) {
                    return Err(Box::new(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        format!("SSRF blocked: host '{host}' resolved to private/local IP {}", addr.ip()),
                    )) as Box<dyn std::error::Error + Send + Sync>);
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
        }
    }
}

struct PooledClients {
    fingerprint: ClientFingerprint,
    search_client: Client,
    download_client: Client,
}

/// Пул долгоживущих `reqwest::Client` по трекеру для переиспользования TCP/TLS-сессий.
#[derive(Default)]
pub struct ClientPool {
    entries: RwLock<HashMap<u32, PooledClients>>,
}

impl ClientPool {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn search_client(&self, cfg: &TrackerConfig) -> anyhow::Result<Client> {
        let fp = ClientFingerprint::from_tracker(cfg);
        {
            let guard = self.entries.read().await;
            if let Some(entry) = guard.get(&cfg.id)
                && entry.fingerprint == fp {
                    return Ok(entry.search_client.clone());
                }
        }
        let search_client = build_search_client(cfg)?;
        let download_client = build_download_client(cfg)?;
        let mut guard = self.entries.write().await;
        guard.insert(
            cfg.id,
            PooledClients {
                fingerprint: fp,
                search_client: search_client.clone(),
                download_client,
            },
        );
        Ok(search_client)
    }

    pub async fn download_client(&self, cfg: &TrackerConfig) -> anyhow::Result<Client> {
        let fp = ClientFingerprint::from_tracker(cfg);
        {
            let guard = self.entries.read().await;
            if let Some(entry) = guard.get(&cfg.id)
                && entry.fingerprint == fp {
                    return Ok(entry.download_client.clone());
                }
        }
        let search_client = build_search_client(cfg)?;
        let download_client = build_download_client(cfg)?;
        let mut guard = self.entries.write().await;
        guard.insert(
            cfg.id,
            PooledClients {
                fingerprint: fp,
                search_client,
                download_client: download_client.clone(),
            },
        );
        Ok(download_client)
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

fn build_safe_search_redirect_policy() -> RedirectPolicy {
    RedirectPolicy::custom(|attempt| {
        if attempt.previous().len() >= MAX_REDIRECT_HOPS {
            return attempt.error("Too many redirects");
        }
        let scheme = attempt.url().scheme().to_string();
        let host = attempt.url().host_str().map(ToOwned::to_owned);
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

fn build_safe_download_redirect_policy(allowed_hosts: Vec<String>) -> RedirectPolicy {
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
        if scheme != "http" && scheme != "https" {
            return attempt.error(format!("Disallowed download redirect scheme: {scheme}"));
        }
        let Some(h) = host else {
            return attempt.error("Download redirect URL missing host");
        };
        if is_forbidden_host(&h) {
            return attempt.error(format!("SSRF blocked download redirect to forbidden host: {h}"));
        }
        if !allowed_hosts.is_empty() && !host_matches_mirrors(&h, &allowed_hosts) {
            return attempt.error(format!(
                "SSRF blocked download redirect to untrusted host '{h}'"
            ));
        }
        attempt.follow()
    })
}

fn apply_common_builder(cfg: &TrackerConfig, redirect_policy: RedirectPolicy) -> anyhow::Result<Client> {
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
        // В прямом режиме проверяем каждый DNS-ответ против локальных/приватных IP (защита от DNS rebinding)
        builder = builder.dns_resolver(Arc::new(SafeDnsResolver));
    }

    if cfg.allow_insecure_tls {
        builder = builder.danger_accept_invalid_certs(true);
    }

    Ok(builder.build()?)
}

pub fn build_search_client(cfg: &TrackerConfig) -> anyhow::Result<Client> {
    apply_common_builder(cfg, build_safe_search_redirect_policy())
}

pub fn build_download_client(cfg: &TrackerConfig) -> anyhow::Result<Client> {
    let hosts = mirror_hosts(&cfg.mirrors);
    apply_common_builder(cfg, build_safe_download_redirect_policy(hosts))
}

/// Потоковое чтение HTTP-тела с жёстким лимитом памяти (прерывается до аллокации большого буфера).
pub async fn read_body_limited(mut resp: Response, max_bytes: usize) -> Result<Vec<u8>, TransportError> {
    if let Some(len) = resp.content_length()
        && len as usize > max_bytes {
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

    while let Some(chunk) = resp.chunk().await.map_err(|e| TransportError::from_reqwest(&e))? {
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

/// Полноценная структурная валидация bencode `.torrent` файла:
/// корневой элемент обязан быть словарём (`d...e`) и содержать ключ `info`.
pub fn validate_bencode_torrent(bytes: &[u8]) -> bool {
    if bytes.len() < 8 || bytes[0] != b'd' {
        return false;
    }
    let mut pos = 1usize;
    let mut has_info = false;
    while pos < bytes.len() {
        if bytes[pos] == b'e' {
            return has_info && pos + 1 == bytes.len();
        }
        let Some(key) = parse_bencode_bytes(bytes, &mut pos) else {
            return false;
        };
        if key == b"info" {
            has_info = true;
        }
        if !skip_bencode_value(bytes, &mut pos, 0) {
            return false;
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

fn skip_bencode_value(data: &[u8], pos: &mut usize, depth: usize) -> bool {
    if depth > 64 || *pos >= data.len() {
        return false;
    }
    match data[*pos] {
        b'i' => {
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
                return false;
            }
            // запрещаем пустой `-` или невалидный `i-0e`
            if &data[start..*pos] == b"-0" {
                return false;
            }
            *pos += 1;
            true
        }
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
    fn validates_real_bencode_torrent_and_rejects_garbage() {
        // Минимальный валидный .torrent: d8:announce14:http://a.b/ann4:infod4:name4:test12:piece lengthi16384e6:pieces0:ee
        let valid = b"d8:announce14:http://a.b/ann4:infod4:name4:test12:piece lengthi16384e6:pieces0:ee";
        assert!(validate_bencode_torrent(valid));

        // Просто начинается на 'd' (как раньше проверялось), но это HTML/текст
        assert!(!validate_bencode_torrent(b"<!doctype html><html>denied</html>"));
        assert!(!validate_bencode_torrent(b"download failed"));
        // Валидный bencode-словарь, но без ключа `info`
        assert!(!validate_bencode_torrent(b"d3:foo3:bare"));
        // Обрезанный bencode
        assert!(!validate_bencode_torrent(b"d4:infod4:name10:shorte"));
    }

    #[test]
    fn matches_allowed_mirror_hosts_and_subdomains() {
        let hosts = vec!["rutor.info".to_string(), "rutracker.org".to_string()];
        assert!(host_matches_mirrors("rutor.info", &hosts));
        assert!(host_matches_mirrors("dl.rutracker.org", &hosts));
        assert!(!host_matches_mirrors("evil-rutor.info", &hosts));
        assert!(!host_matches_mirrors("127.0.0.1", &hosts));
    }
}
