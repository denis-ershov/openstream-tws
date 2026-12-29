pub mod bigfangroup;
pub mod declarative;
pub mod kinozal;
pub mod nnmclub;
pub mod riperam;
pub mod rutor;
pub mod rutracker;
pub mod selezen;
pub mod torrentby;

use crate::models::GatewayStats;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex as StdMutex};

use reqwest::header::{
    ACCEPT, ACCEPT_LANGUAGE, CONTENT_TYPE, COOKIE, HeaderMap, HeaderValue, LOCATION, SET_COOKIE,
    USER_AGENT,
};
use reqwest::{Client, Response};

use crate::encoding::{TrackerEncoding, decode_html, encode_form_body};
use crate::models::{
    DownloadArtifact, SearchRequest, TrackerCapabilities, TrackerConfig, TrackerRelease,
};
use crate::security::is_forbidden_host;
use crate::trackers::declarative::{DeclarativeAdapter, DeclarativeTrackerSpec};
use crate::transport::{
    AccessState, GatewayMethod, MAX_HTML_BYTES, MAX_TORRENT_BYTES, TransportError,
    classify_html_body, classify_http_response, read_body_limited, read_body_prefix,
    send_via_gateway, validate_bencode_torrent,
};

pub const DEFAULT_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// Клиент без следования редиректам — только для логинов Kinozal/RuTracker:
/// успешный вход приходит как 302 с сессионной cookie, а общий пул-клиент
/// следует редиректу и теряет Set-Cookie. Политика на уровне запроса в
/// reqwest 0.12 недоступна, поэтому отдельный клиент.
pub fn no_redirect_client() -> &'static Client {
    static CLIENT: std::sync::OnceLock<Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .expect("no-redirect login client")
    })
}

const ERROR_SNIPPET_MAX_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone)]
pub struct TrackerAuthContext {
    pub(crate) deadline: Option<std::time::Instant>,
    pub username: Option<String>,
    pub password: Option<String>,
    pub cookie: Option<String>,
    pub user_agent: Option<String>,
    pub(crate) gateway_policy: crate::security::GatewayPolicy,
    pub gateway_url: Option<String>,
    pub gateway_token: Option<String>,
    refreshed_cookie: Arc<StdMutex<Option<String>>>,
    refreshed_user_agent: Arc<StdMutex<Option<String>>>,
    gateway_stats: Arc<StdMutex<GatewayStats>>,
}

impl TrackerAuthContext {
    pub fn new(
        username: Option<String>,
        password: Option<String>,
        cookie: Option<String>,
        gateway_url: Option<String>,
        gateway_token: Option<String>,
    ) -> Self {
        Self::with_user_agent(username, password, cookie, None, gateway_url, gateway_token)
    }

    pub fn with_user_agent(
        username: Option<String>,
        password: Option<String>,
        cookie: Option<String>,
        user_agent: Option<String>,
        gateway_url: Option<String>,
        gateway_token: Option<String>,
    ) -> Self {
        Self {
            deadline: None,
            username,
            password,
            cookie,
            user_agent: user_agent.filter(|s| !s.trim().is_empty()),
            gateway_policy: Default::default(),
            gateway_url: gateway_url.filter(|s| !s.trim().is_empty()),
            gateway_token: gateway_token.filter(|s| !s.trim().is_empty()),
            refreshed_cookie: Arc::new(StdMutex::new(None)),
            refreshed_user_agent: Arc::new(StdMutex::new(None)),
            gateway_stats: Default::default(),
        }
    }

    pub fn record_refreshed_cookie(&self, cookie: String) {
        if !cookie.trim().is_empty()
            && let Ok(mut guard) = self.refreshed_cookie.lock()
        {
            *guard = Some(cookie);
        }
    }

    pub fn take_refreshed_cookie(&self) -> Option<String> {
        self.refreshed_cookie
            .lock()
            .ok()
            .and_then(|mut guard| guard.take())
    }

    pub fn record_refreshed_user_agent(&self, ua: String) {
        if !ua.trim().is_empty()
            && let Ok(mut guard) = self.refreshed_user_agent.lock()
        {
            *guard = Some(ua);
        }
    }

    pub fn take_refreshed_user_agent(&self) -> Option<String> {
        self.refreshed_user_agent
            .lock()
            .ok()
            .and_then(|mut guard| guard.take())
    }

    pub fn with_gateway_policy(mut self, policy: crate::security::GatewayPolicy) -> Self {
        self.gateway_policy = policy;
        self
    }

    pub(crate) fn record_gateway(&self, elapsed: std::time::Duration, succeeded: bool) {
        let mut stats = self.gateway_stats.lock().unwrap_or_else(|e| e.into_inner());
        stats.gateway_attempted = true;
        stats.gateway_succeeded |= succeeded;
        *stats.gateway_latency_ms.get_or_insert(0) += elapsed.as_millis() as u64;
    }

    pub fn gateway_stats(&self) -> GatewayStats {
        *self.gateway_stats.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn used_gateway(&self) -> bool {
        self.gateway_stats().gateway_succeeded
    }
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

    /// Получение ленты свежих раздач для автономного Feed Engine (в хронологическом порядке,
    /// без сортировки по сидерам и без зависимости от поведения пустого поискового запроса).
    fn fetch_latest<'a>(
        &'a self,
        client: &'a Client,
        base_url: &'a str,
        cfg: &'a TrackerConfig,
        auth: &'a TrackerAuthContext,
        limit: usize,
    ) -> BoxFuture<'a, anyhow::Result<Vec<TrackerRelease>>> {
        Box::pin(async move {
            let req = SearchRequest {
                query: String::new(),
                imdb_id: None,
                categories: Vec::new(),
                indexer_ids: Some(vec![cfg.id]),
                include_disabled: true,
                ignore_cooldown: false,
                limit,
                bypass_cache: true,
            };
            let mut items = self.search(client, base_url, cfg, auth, &req).await?;
            if limit > 0 && items.len() > limit {
                items.truncate(limit);
            }
            Ok(items)
        })
    }

    /// Пагинированное получение ленты свежих раздач для catch-up в Feed Engine (`page = 0, 1, 2...`).
    fn fetch_latest_page<'a>(
        &'a self,
        client: &'a Client,
        base_url: &'a str,
        cfg: &'a TrackerConfig,
        auth: &'a TrackerAuthContext,
        page: usize,
        limit: usize,
    ) -> BoxFuture<'a, anyhow::Result<Vec<TrackerRelease>>> {
        Box::pin(async move {
            if page == 0 {
                self.fetch_latest(client, base_url, cfg, auth, limit).await
            } else {
                Ok(Vec::new())
            }
        })
    }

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
        let snippet_bytes = read_body_prefix(resp, ERROR_SNIPPET_MAX_BYTES)
            .await
            .map(|(b, _)| b)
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

fn should_fallback_to_gateway(err: &anyhow::Error) -> bool {
    let te = TransportError::from_anyhow(err);
    te.retry_after_secs.is_none()
        && matches!(
            te.state,
            AccessState::AccessDenied
                | AccessState::ChallengeRequired
                | AccessState::CaptchaRequired
                | AccessState::NetworkError
        )
}

async fn checked_fallback(
    gateway: &str,
    method: GatewayMethod,
    url: &str,
    cfg: &TrackerConfig,
    auth: &TrackerAuthContext,
    direct_retry: Option<(&Client, TrackerEncoding)>,
    mut direct: TransportError,
) -> anyhow::Result<String> {
    let remaining = auth.deadline.map(|d| {
        d.saturating_duration_since(std::time::Instant::now())
            .saturating_sub(std::time::Duration::from_millis(100))
    });
    let budget = remaining.map_or(cfg.timeout_secs, |r| r.as_secs().min(cfg.timeout_secs));
    if budget < 5 && remaining.is_some() {
        direct
            .message
            .push_str(" · недостаточно времени для проверки шлюза");
        return Err(direct.into());
    }
    if let Err(err) = auth.gateway_policy.authorize(gateway) {
        direct.message.push_str(&format!(" · шлюз: {err}"));
        return Err(direct.into());
    }
    let started = std::time::Instant::now();
    let request = send_via_gateway(
        &auth.gateway_policy,
        gateway,
        auth.gateway_token.as_deref(),
        method,
        url,
        auth.cookie.as_deref(),
        budget,
    );
    let response = if let Some(left) = remaining {
        tokio::time::timeout(left, request)
            .await
            .unwrap_or_else(|_| {
                Err(TransportError::new(
                    AccessState::NetworkError,
                    "Истёк срок проверки шлюза",
                ))
            })
    } else {
        request.await
    };
    let failure = match response {
        Ok(gw) => {
            let gw_clearance = clearance_cookie_pair(gw.cookies.as_deref());
            let gw_ua = gw.user_agent.clone();
            match validate_gateway_html(gw, cfg, auth) {
                Ok(html) => {
                    auth.record_gateway(started.elapsed(), true);
                    return Ok(html);
                }
                Err(err) => {
                    let te = TransportError::from_anyhow(&err);
                    // Cookie-less шлюзы (например, Byparr) не принимают входящие cookies
                    // (bb_session/uid), но возвращают валидный `cf_clearance` + UA.
                    // Если у трекера уже есть сохранённая сессия/ручная cookie, пробуем
                    // один прямой GET с подмешанным clearance и UA браузера шлюза.
                    if let Some((client, encoding)) = direct_retry
                        && let Some(clearance) = gw_clearance
                        && auth.cookie.is_some()
                        && matches!(
                            te.state,
                            AccessState::SessionExpired
                                | AccessState::CaptchaRequired
                                | AccessState::AuthenticationRequired
                        )
                    {
                        let mut retry_auth = auth.clone();
                        retry_auth.cookie =
                            Some(merge_cookie_headers(auth.cookie.as_deref(), &clearance));
                        if let Some(ref ua) = gw_ua {
                            retry_auth.user_agent = Some(ua.clone());
                        }
                        if let Ok(resp) = client
                            .get(url)
                            .headers(auth_headers(&retry_auth))
                            .send()
                            .await
                        {
                            match fetch_html_checked(resp, cfg, encoding).await {
                                Ok(html) => {
                                    auth.record_refreshed_cookie(clearance);
                                    if let Some(ua) = gw_ua {
                                        auth.record_refreshed_user_agent(ua);
                                    }
                                    auth.record_gateway(started.elapsed(), true);
                                    return Ok(html);
                                }
                                Err(retry_err) => {
                                    let retry_te = TransportError::from_anyhow(&retry_err);
                                    if retry_te.state == AccessState::SessionExpired {
                                        auth.record_gateway(started.elapsed(), true);
                                        return Err(retry_err);
                                    }
                                }
                            }
                        }
                    }
                    te
                }
            }
        }
        Err(err) => err,
    };
    auth.record_gateway(started.elapsed(), false);
    direct
        .message
        .push_str(&format!(" · шлюз: {}", failure.message));
    if failure.state == AccessState::RateLimited {
        direct.state = failure.state;
        direct.retry_after_secs = failure.retry_after_secs;
        direct.http_status = failure.http_status;
    }
    Err(direct.into())
}

fn validate_gateway_html(
    gw: crate::transport::GatewayHttpResponse,
    cfg: &TrackerConfig,
    auth: &TrackerAuthContext,
) -> anyhow::Result<String> {
    if !gw.status.is_success() {
        return Err(classify_http_response(&cfg.name, gw.status, &gw.headers, &gw.body).into());
    }
    if let Some(err) = classify_html_body(&cfg.slug, &cfg.name, &gw.body, cfg.requires_auth) {
        return Err(err.into());
    }
    if let Some(fresh_cookie) = gw.cookies {
        auth.record_refreshed_cookie(fresh_cookie);
    }
    if let Some(fresh_ua) = gw.user_agent {
        auth.record_refreshed_user_agent(fresh_ua);
    }
    Ok(gw.body)
}

/// Адаптивный HTTP GET с автоматической маршрутизацией через настроенный External Gateway
/// при получении 403 / anti-bot challenge / CAPTCHA / сетевой ошибки.
pub async fn transport_get_html(
    client: &Client,
    url: &str,
    cfg: &TrackerConfig,
    auth: &TrackerAuthContext,
    encoding: TrackerEncoding,
) -> anyhow::Result<String> {
    let direct_res = match client.get(url).headers(auth_headers(auth)).send().await {
        Ok(resp) => fetch_html_checked(resp, cfg, encoding).await,
        Err(e) => Err(TransportError::from_reqwest(&e).into()),
    };

    match direct_res {
        Ok(html) => Ok(html),
        Err(err) => {
            if let Some(ref gw_url) = auth.gateway_url
                && should_fallback_to_gateway(&err)
            {
                return checked_fallback(
                    gw_url,
                    GatewayMethod::Get,
                    url,
                    cfg,
                    auth,
                    Some((client, encoding)),
                    TransportError::from_anyhow(&err),
                )
                .await;
            }
            Err(err)
        }
    }
}

/// Адаптивный HTTP POST (application/x-www-form-urlencoded) с автоматической маршрутизацией
/// через настроенный External Gateway при 403 / challenge / CAPTCHA / сетевой ошибке.
pub async fn transport_post_form_html(
    client: &Client,
    url: &str,
    form_pairs: &[(&str, &str)],
    cfg: &TrackerConfig,
    auth: &TrackerAuthContext,
    encoding: TrackerEncoding,
) -> anyhow::Result<String> {
    let body = encode_form_body(form_pairs, encoding);
    let mut headers = auth_headers(auth);
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("application/x-www-form-urlencoded"),
    );

    let direct_res = match client
        .post(url)
        .headers(headers)
        .body(body.clone())
        .send()
        .await
    {
        Ok(resp) => fetch_html_checked(resp, cfg, encoding).await,
        Err(e) => Err(TransportError::from_reqwest(&e).into()),
    };

    match direct_res {
        Ok(html) => Ok(html),
        Err(err) => {
            if let Some(ref gw_url) = auth.gateway_url
                && should_fallback_to_gateway(&err)
            {
                return checked_fallback(
                    gw_url,
                    GatewayMethod::PostForm(body),
                    url,
                    cfg,
                    auth,
                    None,
                    TransportError::from_anyhow(&err),
                )
                .await;
            }
            Err(err)
        }
    }
}

pub fn auth_headers(auth: &TrackerAuthContext) -> HeaderMap {
    let mut headers = HeaderMap::new();
    let ua_val = auth
        .user_agent
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|s| HeaderValue::from_str(s).ok())
        .unwrap_or_else(|| HeaderValue::from_static(DEFAULT_UA));
    headers.insert(USER_AGENT, ua_val);
    headers.insert(
        ACCEPT,
        HeaderValue::from_static(
            "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,*/*;q=0.8",
        ),
    );
    headers.insert(
        ACCEPT_LANGUAGE,
        HeaderValue::from_static("ru-RU,ru;q=0.9,en-US;q=0.8,en;q=0.7"),
    );
    if let Some(cookie) = auth
        .cookie
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        && let Ok(val) = HeaderValue::from_str(cookie)
    {
        headers.insert(COOKIE, val);
    }
    headers
}

async fn checked_login_response(
    resp: reqwest::Response,
    slug: &str,
    encoding: TrackerEncoding,
) -> anyhow::Result<(Option<String>, String)> {
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = read_body_limited(resp, MAX_HTML_BYTES).await?;
    let html = decode_html(&bytes, encoding);
    // Успешный логин часто — 302 с сессионной cookie в Set-Cookie; редирект
    // вызывающий код не выполняет, чтобы cookie не потерялись.
    if status.is_redirection()
        && let Some(cookie) = extract_set_cookies(&headers)
    {
        return Ok((Some(cookie), String::new()));
    }
    if !status.is_success() {
        return Err(classify_http_response(slug, status, &headers, &html).into());
    }
    if let Some(err) = classify_html_body(slug, slug, &html, true) {
        return Err(err.into());
    }
    let cookie = extract_set_cookies(&headers);
    if cookie.is_none() {
        return Err(TransportError::new(
            AccessState::AuthenticationRequired,
            "Сервер не подтвердил вход",
        )
        .into());
    }
    Ok((cookie, html))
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

/// Одна пара `cf_clearance=...` из Cookie-строки (для входа по паролю:
/// сессионные cookie не отправляем, а clearance от шлюза — отправляем).
pub fn clearance_cookie_pair(cookie: Option<&str>) -> Option<String> {
    cookie?
        .split(';')
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, value)| *name == "cf_clearance" && !value.trim().is_empty())
        .map(|(name, value)| format!("{name}={}", value.trim()))
}

/// Слияние двух Cookie-строк: пары из `fresh` перезаписывают одноимённые
/// в `existing`, порядок существующих имён сохраняется.
pub fn merge_cookie_headers(existing: Option<&str>, fresh: &str) -> String {
    let mut merged: Vec<(String, String)> = Vec::new();
    let mut apply = |raw: &str| {
        for pair in raw.split(';') {
            let Some((name, value)) = pair.trim().split_once('=') else {
                continue;
            };
            let (name, value) = (name.trim().to_string(), value.trim().to_string());
            if name.is_empty() {
                continue;
            }
            if let Some(slot) = merged.iter_mut().find(|(n, _)| *n == name) {
                slot.1 = value;
            } else {
                merged.push((name, value));
            }
        }
    };
    if let Some(existing) = existing {
        apply(existing);
    }
    apply(fresh);
    merged
        .iter()
        .map(|(n, v)| format!("{n}={v}"))
        .collect::<Vec<_>>()
        .join("; ")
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
        && let Some(loc) = resp.headers().get(LOCATION).and_then(|v| v.to_str().ok())
    {
        let trimmed = loc.trim();
        if trimmed.starts_with("magnet:") {
            return Ok(DownloadArtifact::Magnet(trimmed.to_string()));
        }
    }

    if !resp.status().is_success() {
        let status = resp.status();
        let headers = resp.headers().clone();
        let snippet_bytes = read_body_prefix(resp, ERROR_SNIPPET_MAX_BYTES)
            .await
            .map(|(b, _)| b)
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
    let re = RE
        .get_or_init(|| regex::Regex::new(r"(?i)(?:btih:|hash[^a-f0-9]*)([a-f0-9]{40})").unwrap());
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
        regex::Regex::new(r"(\d+(?:\.\d+)?)\s*(tib|tb|тб|gib|gb|гб|mib|mb|мб|kib|kb|кб|b|б)")
            .unwrap()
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
    if is_tv { vec![5000] } else { vec![2000] }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clearance_pair_and_cookie_merge() {
        assert_eq!(
            clearance_cookie_pair(Some("bb_session=abc; cf_clearance=tok123; other=1")),
            Some("cf_clearance=tok123".to_string())
        );
        assert_eq!(clearance_cookie_pair(Some("bb_session=abc")), None);
        assert_eq!(clearance_cookie_pair(None), None);
        assert_eq!(
            merge_cookie_headers(
                Some("bb_session=old; cf_clearance=stale"),
                "cf_clearance=fresh; extra=1"
            ),
            "bb_session=old; cf_clearance=fresh; extra=1"
        );
        assert_eq!(
            merge_cookie_headers(None, "cf_clearance=fresh"),
            "cf_clearance=fresh"
        );
    }

    #[tokio::test]
    async fn failed_gateway_attempt_is_distinct_from_no_attempt() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/gateway", listener.local_addr().unwrap());
        let app = axum::Router::new().route(
            "/gateway",
            axum::routing::post(|| async { axum::http::StatusCode::INTERNAL_SERVER_ERROR }),
        );
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let cfg = crate::storage::default_trackers(5).remove(0);
        let mut auth = TrackerAuthContext::new(None, None, None, Some(endpoint.clone()), None);
        for allowed in [false, true] {
            if allowed {
                auth = auth
                    .with_gateway_policy(crate::security::GatewayPolicy::parse(&endpoint).unwrap());
            }
            let err = TransportError::new(AccessState::NetworkError, "Ошибка сети");
            assert!(
                checked_fallback(
                    &endpoint,
                    GatewayMethod::Get,
                    "https://example.org",
                    &cfg,
                    &auth,
                    None,
                    err,
                )
                .await
                .is_err()
            );
            let stats = auth.gateway_stats();
            assert_eq!(stats.gateway_attempted, allowed);
            assert_eq!(stats.gateway_latency_ms.is_some(), allowed);
            assert!(!stats.gateway_succeeded && !auth.used_gateway());
        }
        server.abort();
    }

    #[tokio::test]
    async fn password_logins_ignore_old_cookie_and_reject_unconfirmed_sessions() {
        use axum::{Router, http::StatusCode, routing::post};
        let login = |headers: axum::http::HeaderMap| async move {
            if headers.contains_key("cookie") {
                return (
                    StatusCode::BAD_REQUEST,
                    [("set-cookie", "unexpected=1")],
                    "stale",
                );
            }
            (StatusCode::OK, [("set-cookie", "lang=ru")], "guest")
        };
        let app = Router::new()
            .route("/takelogin.php", post(login))
            .route("/forum/login.php", post(login));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let auth = TrackerAuthContext::new(
            Some("test".into()),
            Some("test".into()),
            Some("old=fixture".into()),
            None,
            None,
        );
        for slug in ["kinozal", "rutracker"] {
            let adapter = adapter_for_slug(slug, &HashMap::new()).unwrap();
            let err = adapter
                .login(&Client::new(), &base, &auth)
                .await
                .unwrap_err();
            assert_eq!(
                TransportError::from_anyhow(&err).state,
                AccessState::AuthenticationRequired
            );
        }
        server.abort();
    }

    #[test]
    fn parses_ru_and_en_sizes() {
        assert_eq!(
            parse_size_bytes("9.1\u{00a0}GB"),
            Some((9.1 * 1073741824.0) as u64)
        );
        assert_eq!(
            parse_size_bytes("16,8 ГБ"),
            Some((16.8 * 1073741824.0) as u64)
        );
        assert_eq!(parse_size_bytes("5368709120"), Some(5368709120));
    }

    #[test]
    fn validates_download_hosts_against_mirrors() {
        let mirrors = vec!["https://rutor.info".to_string()];
        assert!(ensure_allowed_download_host("https://rutor.info/download/123", &mirrors).is_ok());
        assert!(
            ensure_allowed_download_host("https://evil.example/download/123", &mirrors).is_err()
        );
        assert!(ensure_allowed_download_host("http://127.0.0.1/download/123", &mirrors).is_err());
        assert!(
            ensure_allowed_download_host(
                "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567",
                &mirrors
            )
            .is_ok()
        );
    }

    #[tokio::test]
    async fn transport_get_html_falls_back_to_external_gateway_on_403_and_captures_cookies() {
        use axum::http::StatusCode as AxumStatus;
        use axum::routing::{get, post};
        use axum::{Json, Router};

        let app = Router::new()
            .route(
                "/tracker",
                get(|| async { (AxumStatus::FORBIDDEN, "<html>Access Denied 403</html>") }),
            )
            .route(
                "/gateway/v1",
                post(|Json(_body): Json<serde_json::Value>| async {
                    Json(serde_json::json!({
                        "status": "ok",
                        "solution": {
                            "status": 200,
                            "response": "<html><table><tr><td><a href=\"/torrent/1\">Release OK</a></td></tr></table></html>",
                            "cookies": [{ "name": "cf_clearance", "value": "gw_cookie_ok" }]
                        }
                    }))
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let cfg = crate::storage::default_trackers(10)
            .into_iter()
            .next()
            .unwrap();
        let auth = TrackerAuthContext::new(
            None,
            None,
            None,
            Some(format!("http://{addr}/gateway/v1")),
            Some("tok".to_string()),
        )
        .with_gateway_policy(
            crate::security::GatewayPolicy::parse(&format!("http://{addr}/gateway/v1")).unwrap(),
        );

        let client = Client::new();
        let html = transport_get_html(
            &client,
            &format!("http://{addr}/tracker"),
            &cfg,
            &auth,
            TrackerEncoding::Utf8,
        )
        .await
        .unwrap();

        assert!(html.contains("Release OK"));
        assert!(auth.used_gateway());
        let stats = auth.gateway_stats();
        assert!(stats.gateway_attempted && stats.gateway_succeeded);
        assert!(stats.gateway_latency_ms.is_some());
        assert_eq!(
            auth.take_refreshed_cookie().as_deref(),
            Some("cf_clearance=gw_cookie_ok")
        );

        srv.abort();
    }
}
