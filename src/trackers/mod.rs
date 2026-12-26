pub mod bigfangroup;
pub mod declarative;
pub mod kinozal;
pub mod nnmclub;
pub mod riperam;
pub mod rutor;
pub mod rutracker;
pub mod selezen;
pub mod torrentby;

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;

use reqwest::header::{HeaderMap, HeaderValue, COOKIE, LOCATION, SET_COOKIE, USER_AGENT};
use reqwest::{Client, Response};

use crate::encoding::{decode_html, TrackerEncoding};
use crate::models::{
    DownloadArtifact, SearchRequest, TrackerCapabilities, TrackerConfig, TrackerRelease,
};
use crate::trackers::declarative::{DeclarativeAdapter, DeclarativeTrackerSpec};
use crate::security::is_forbidden_host;
use crate::transport::{
    classify_html_body, classify_http_response, read_body_limited, validate_bencode_torrent,
    AccessState, TransportError, MAX_HTML_BYTES, MAX_TORRENT_BYTES,
};

pub const DEFAULT_UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

const ERROR_SNIPPET_MAX_BYTES: usize = 32 * 1024;

#[derive(Debug, Clone)]
pub struct TrackerAuthContext {
    pub username: Option<String>,
    pub password: Option<String>,
    pub cookie: Option<String>,
}

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub trait TrackerAdapter: Send + Sync {
    #[allow(dead_code)]
    fn slug(&self) -> &'static str;

    fn login<'a>(
        &'a self,
        client: &'a Client,
        base_url: &'a str,
        auth: &'a TrackerAuthContext,
    ) -> BoxFuture<'a, anyhow::Result<Option<String>>> {
        let _ = (client, base_url, auth);
        Box::pin(async { Ok(None) })
    }

    fn search<'a>(
        &'a self,
        client: &'a Client,
        base_url: &'a str,
        cfg: &'a TrackerConfig,
        auth: &'a TrackerAuthContext,
        req: &'a SearchRequest,
    ) -> BoxFuture<'a, anyhow::Result<Vec<TrackerRelease>>>;

    fn download<'a>(
        &'a self,
        client: &'a Client,
        base_url: &'a str,
        auth: &'a TrackerAuthContext,
        target: &'a str,
    ) -> BoxFuture<'a, anyhow::Result<DownloadArtifact>> {
        Box::pin(async move { default_download(client, base_url, auth, target).await })
    }
}

pub fn adapter_for_slug(
    slug: &str,
    declarative: &HashMap<String, DeclarativeTrackerSpec>,
) -> Option<Box<dyn TrackerAdapter>> {
    match slug {
        "rutor" => Some(Box::new(rutor::RuTorAdapter)),
        "nnmclub" => Some(Box::new(nnmclub::NnmClubAdapter)),
        "bigfangroup" => Some(Box::new(bigfangroup::BigFanGroupAdapter)),
        "kinozal" => Some(Box::new(kinozal::KinozalAdapter)),
        "rutracker" => Some(Box::new(rutracker::RuTrackerAdapter)),
        "selezen" => Some(Box::new(selezen::SelezenAdapter)),
        "riperam" => Some(Box::new(riperam::RiperAmAdapter)),
        "torrentby" => Some(Box::new(torrentby::TorrentByAdapter)),
        other => declarative
            .get(&other.to_ascii_lowercase())
            .cloned()
            .map(|spec| Box::new(DeclarativeAdapter::new(spec)) as Box<dyn TrackerAdapter>),
    }
}

pub fn capabilities_for_slug(
    slug: &str,
    declarative: &HashMap<String, DeclarativeTrackerSpec>,
) -> TrackerCapabilities {
    if let Some(spec) = declarative.get(&slug.to_ascii_lowercase()) {
        return spec.capabilities();
    }
    match slug {
        "rutor" => TrackerCapabilities {
            supports_imdb: true,
            supports_movies: true,
            supports_tv: true,
            supports_anime: true,
            encoding: "utf-8".to_string(),
            declarative: false,
        },
        "nnmclub" | "bigfangroup" | "kinozal" | "rutracker" => TrackerCapabilities {
            supports_imdb: false,
            supports_movies: true,
            supports_tv: true,
            supports_anime: true,
            encoding: "windows-1251".to_string(),
            declarative: false,
        },
        "selezen" => TrackerCapabilities {
            supports_imdb: true,
            supports_movies: true,
            supports_tv: true,
            supports_anime: false,
            encoding: "utf-8".to_string(),
            declarative: false,
        },
        _ => TrackerCapabilities::default(),
    }
}

/// Единая обработка HTTP-ответа поиска:
/// - проверяет HTTP-статус и классифицирует 401/403/429/CF-челлендж;
/// - потоково читает тело с жёстким лимитом `MAX_HTML_BYTES`;
/// - декодирует HTML и прогоняет через `classify_html_body` (капча, JS-челлендж, истёкшая сессия).
pub async fn fetch_html_checked(
    resp: Response,
    cfg: &TrackerConfig,
    encoding: TrackerEncoding,
) -> anyhow::Result<String> {
    let status = resp.status();
    let headers = resp.headers().clone();

    if !status.is_success() {
        let snippet_bytes = read_body_limited(resp, ERROR_SNIPPET_MAX_BYTES)
            .await
            .unwrap_or_default();
        let snippet = decode_html(&snippet_bytes, encoding);
        return Err(classify_http_response(&cfg.name, status, &headers, &snippet).into());
    }

    let bytes = read_body_limited(resp, MAX_HTML_BYTES).await?;
    let html_text = decode_html(&bytes, encoding);

    if let Some(err) = classify_html_body(&cfg.slug, &cfg.name, &html_text, cfg.requires_auth) {
        return Err(err.into());
    }

    Ok(html_text)
}

pub fn auth_headers(auth: &TrackerAuthContext) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(USER_AGENT, HeaderValue::from_static(DEFAULT_UA));
    if let Some(cookie) = auth.cookie.as_deref().map(str::trim).filter(|s| !s.is_empty())
        && let Ok(val) = HeaderValue::from_str(cookie) {
            headers.insert(COOKIE, val);
        }
    headers
}

pub fn extract_set_cookies(headers: &HeaderMap) -> Option<String> {
    let pairs: Vec<String> = headers
        .get_all(SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .filter_map(|s| s.split(';').next())
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.contains('='))
        .map(ToOwned::to_owned)
        .collect();
    if pairs.is_empty() {
        None
    } else {
        Some(pairs.join("; "))
    }
}

pub fn resolve_url(base_url: &str, href: &str) -> String {
    let trimmed = href.trim();
    if trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("magnet:")
    {
        return trimmed.to_string();
    }
    let base = base_url.trim_end_matches('/');
    let clean = trimmed.trim_start_matches("./");
    if clean.starts_with('/') {
        format!("{base}{clean}")
    } else {
        format!("{base}/{clean}")
    }
}

/// Защита от SSRF: разрешаем проксировать скачивание только на хосты из настроенных зеркал трекера
/// (и дополнительно блокируем локальные/приватные хосты и IP).
pub fn ensure_allowed_download_host(target_url: &str, mirrors: &[String]) -> anyhow::Result<()> {
    if target_url.starts_with("magnet:") {
        return Ok(());
    }
    let parsed = url::Url::parse(target_url)?;
    let scheme = parsed.scheme();
    if scheme != "http" && scheme != "https" {
        anyhow::bail!("Disallowed download scheme: {scheme}");
    }
    let target_host = parsed
        .host_str()
        .ok_or_else(|| anyhow::anyhow!("Missing host in download URL"))?
        .to_ascii_lowercase();

    if is_forbidden_host(&target_host) {
        anyhow::bail!("SSRF blocked: forbidden download host '{target_host}'");
    }

    let allowed = mirrors.iter().any(|mirror| {
        url::Url::parse(mirror)
            .ok()
            .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
            .map(|host| target_host == host || target_host.ends_with(&format!(".{host}")))
            .unwrap_or(false)
    });

    if !allowed {
        anyhow::bail!("Download host '{target_host}' is not in tracker mirrors");
    }
    Ok(())
}

pub async fn default_download(
    client: &Client,
    base_url: &str,
    auth: &TrackerAuthContext,
    target: &str,
) -> anyhow::Result<DownloadArtifact> {
    if target.starts_with("magnet:") {
        return Ok(DownloadArtifact::Magnet(target.to_string()));
    }
    let url = resolve_url(base_url, target);
    let resp = client
        .get(&url)
        .headers(auth_headers(auth))
        .send()
        .await
        .map_err(|e| TransportError::from_reqwest(&e))?;

    // Если редирект был остановлен политикой из-за Location: magnet:...
    if resp.status().is_redirection()
        && let Some(loc) = resp.headers().get(LOCATION).and_then(|v| v.to_str().ok()) {
            let trimmed = loc.trim();
            if trimmed.starts_with("magnet:") {
                return Ok(DownloadArtifact::Magnet(trimmed.to_string()));
            }
        }

    if !resp.status().is_success() {
        let status = resp.status();
        let headers = resp.headers().clone();
        let snippet_bytes = read_body_limited(resp, ERROR_SNIPPET_MAX_BYTES)
            .await
            .unwrap_or_default();
        let snippet = String::from_utf8_lossy(&snippet_bytes);
        return Err(classify_http_response("Download", status, &headers, &snippet).into());
    }

    let bytes = read_body_limited(resp, MAX_TORRENT_BYTES).await?;
    if validate_bencode_torrent(&bytes) {
        return Ok(DownloadArtifact::TorrentBytes {
            bytes,
            filename: "release.torrent".to_string(),
        });
    }

    // Иногда трекер отдаёт HTML со ссылкой magnet:
    let text = String::from_utf8_lossy(&bytes);
    if let Some(magnet) = extract_magnet_from_text(&text) {
        return Ok(DownloadArtifact::Magnet(magnet));
    }

    Err(TransportError::new(
        AccessState::ParseError,
        "Upstream did not return a valid bencode .torrent file or magnet link",
    )
    .into())
}

pub fn extract_magnet_from_text(text: &str) -> Option<String> {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r#"magnet:\?xt=urn:btih:[^\s"'<>]+"#).unwrap());
    re.find(text).map(|m| m.as_str().to_string())
}

pub fn extract_info_hash(text: &str) -> Option<String> {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| {
        regex::Regex::new(r"(?i)(?:btih:|hash[^a-f0-9]*)([a-f0-9]{40})").unwrap()
    });
    if let Some(caps) = re.captures(text) {
        return Some(caps[1].to_ascii_lowercase());
    }
    static RE_PLAIN: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let plain = RE_PLAIN.get_or_init(|| regex::Regex::new(r"\b([a-fA-F0-9]{40})\b").unwrap());
    plain.captures(text).map(|c| c[1].to_ascii_lowercase())
}

pub fn parse_size_bytes(raw: &str) -> Option<u64> {
    let normalized = raw
        .replace('\u{00a0}', " ")
        .replace(',', ".")
        .trim()
        .to_lowercase();

    // Чистый байтовый размер (например, <u>5368709120</u> на NNM-Club)
    if let Ok(bytes) = normalized.parse::<u64>() {
        return Some(bytes);
    }

    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| {
        regex::Regex::new(r"(\d+(?:\.\d+)?)\s*(tib|tb|тб|gib|gb|гб|mib|mb|мб|kib|kb|кб|b|б)").unwrap()
    });
    let caps = re.captures(&normalized)?;
    let num: f64 = caps[1].parse().ok()?;
    let unit = &caps[2];
    let mult: f64 = match unit {
        "tib" | "tb" | "тб" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        "gib" | "gb" | "гб" => 1024.0 * 1024.0 * 1024.0,
        "mib" | "mb" | "мб" => 1024.0 * 1024.0,
        "kib" | "kb" | "кб" => 1024.0,
        _ => 1.0,
    };
    Some((num * mult) as u64)
}

pub fn parse_u32(raw: &str) -> Option<u32> {
    let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
    digits.parse::<u32>().ok()
}

pub fn infer_video_categories(title: &str) -> Vec<u32> {
    let lower = title.to_ascii_lowercase();
    let is_tv = lower.contains("сезон")
        || lower.contains("season")
        || regex::Regex::new(r"(?i)\b(?:s\d{1,2}e\d{1,3}|\d{1,2}x\d{1,3}|s\d{1,2})\b")
            .map(|r| r.is_match(&lower))
            .unwrap_or(false);
    if is_tv {
        vec![5000]
    } else {
        vec![2000]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ru_and_en_sizes() {
        assert_eq!(parse_size_bytes("9.1\u{00a0}GB"), Some((9.1 * 1073741824.0) as u64));
        assert_eq!(parse_size_bytes("16,8 ГБ"), Some((16.8 * 1073741824.0) as u64));
        assert_eq!(parse_size_bytes("5368709120"), Some(5368709120));
    }

    #[test]
    fn validates_download_hosts_against_mirrors() {
        let mirrors = vec!["https://rutor.info".to_string()];
        assert!(ensure_allowed_download_host("https://rutor.info/download/123", &mirrors).is_ok());
        assert!(ensure_allowed_download_host("https://evil.example/download/123", &mirrors).is_err());
        assert!(ensure_allowed_download_host("http://127.0.0.1/download/123", &mirrors).is_err());
        assert!(ensure_allowed_download_host(
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567",
            &mirrors
        )
        .is_ok());
    }
}
