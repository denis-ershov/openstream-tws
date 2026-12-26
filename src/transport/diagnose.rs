use std::time::Instant;

use reqwest::Client;
use serde::Serialize;

use crate::models::TrackerConfig;
use crate::trackers::{auth_headers, TrackerAuthContext};
use crate::transport::gateway::{send_via_gateway, GatewayMethod};
use crate::transport::{
    classify_html_body, classify_http_response, read_body_prefix, AccessState, TransportError,
};

const DIAGNOSE_BODY_PREFIX_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MirrorDiagnostic {
    pub mirror: String,
    pub reachable: bool,
    pub latency_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub http_status: Option<u16>,
    pub access_state: AccessState,
    pub body_bytes: usize,
    pub body_truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_header: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cf_ray: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Проверка реального поискового эндпоинта (а не только главной страницы)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search_probe_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search_http_status: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search_access_state: Option<AccessState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search_latency_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search_error: Option<String>,
    /// Проверка через настроенный External Gateway (если задан)
    pub gateway_tested: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gateway_http_status: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gateway_access_state: Option<AccessState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gateway_latency_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gateway_error: Option<String>,
    pub recommendation: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackerDiagnosticReport {
    pub tracker_id: u32,
    pub slug: String,
    pub name: String,
    pub uses_proxy: bool,
    pub uses_external_gateway: bool,
    pub has_session: bool,
    pub has_manual_cookie: bool,
    pub mirrors: Vec<MirrorDiagnostic>,
}

fn search_probe_url_for_slug(slug: &str, mirror: &str) -> Option<String> {
    let base = mirror.trim_end_matches('/');
    match slug {
        "rutor" => Some(format!("{base}/search/0/0/100/0/2026")),
        "nnmclub" => Some(format!("{base}/forum/tracker.php")),
        "bigfangroup" => Some(format!(
            "{base}/browse.php?ajax=1&search=2026&cat=0&incldead=1&year=0&format=0"
        )),
        "kinozal" => Some(format!(
            "{base}/browse.php?s=2026&g=0&c=0&v=0&d=0&w=0&t=0&f=0"
        )),
        "rutracker" => Some(format!("{base}/forum/tracker.php")),
        "selezen" => Some(format!("{base}/index.php")),
        "riperam" => Some(format!(
            "{base}/search.php?tracker_search=torrent&keywords=2026&terms=all&fp=0&sc=1&sf=titleonly&sr=topics&sk=t&sd=d&st=0&ch=300&t=0"
        )),
        "torrentby" => Some(format!("{base}/today/")),
        _ => None,
    }
}

/// Проводит расширенную диагностику каждого зеркала трекера:
/// 1) Главная страница (потоковое чтение префикса до 256 КБ без потери тела),
/// 2) Реальный поисковый эндпоинт трекера,
/// 3) Реальный пробный запрос через External Gateway (если настроен).
pub async fn diagnose_tracker(
    client: &Client,
    tracker: &TrackerConfig,
    auth: &TrackerAuthContext,
) -> TrackerDiagnosticReport {
    let mut results = Vec::with_capacity(tracker.mirrors.len());

    for mirror in &tracker.mirrors {
        let started = Instant::now();
        let mut diag = match client.get(mirror).headers(auth_headers(auth)).send().await {
            Ok(resp) => {
                let latency_ms = started.elapsed().as_millis() as u64;
                let status = resp.status();
                let headers = resp.headers().clone();
                let server_header = headers
                    .get("server")
                    .and_then(|v| v.to_str().ok())
                    .map(ToOwned::to_owned);
                let cf_ray = headers
                    .get("cf-ray")
                    .and_then(|v| v.to_str().ok())
                    .map(ToOwned::to_owned);
                let location = headers
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .map(ToOwned::to_owned);

                let (body_bytes, body_truncated, body_text, read_err) =
                    match read_body_prefix(resp, DIAGNOSE_BODY_PREFIX_BYTES).await {
                        Ok((bytes, truncated)) => {
                            let len = bytes.len();
                            let text = String::from_utf8_lossy(&bytes).into_owned();
                            (len, truncated, text, None)
                        }
                        Err(e) => (0, false, String::new(), Some(e)),
                    };

                let (access_state, error) = if let Some(re) = read_err {
                    (re.state, Some(re.message))
                } else if !status.is_success() {
                    let te = classify_http_response(&tracker.name, status, &headers, &body_text);
                    (te.state, Some(te.message))
                } else if let Some(te) = classify_html_body(
                    &tracker.slug,
                    &tracker.name,
                    &body_text,
                    tracker.requires_auth,
                ) {
                    (te.state, Some(te.message))
                } else {
                    (AccessState::Available, None)
                };

                MirrorDiagnostic {
                    mirror: mirror.clone(),
                    reachable: true,
                    latency_ms,
                    http_status: Some(status.as_u16()),
                    access_state,
                    body_bytes,
                    body_truncated,
                    server_header,
                    cf_ray,
                    location,
                    error,
                    search_probe_url: None,
                    search_http_status: None,
                    search_access_state: None,
                    search_latency_ms: None,
                    search_error: None,
                    gateway_tested: false,
                    gateway_http_status: None,
                    gateway_access_state: None,
                    gateway_latency_ms: None,
                    gateway_error: None,
                    recommendation: String::new(),
                }
            }
            Err(err) => {
                let latency_ms = started.elapsed().as_millis() as u64;
                let te = TransportError::from_reqwest(&err);
                MirrorDiagnostic {
                    mirror: mirror.clone(),
                    reachable: false,
                    latency_ms,
                    http_status: te.http_status,
                    access_state: te.state,
                    body_bytes: 0,
                    body_truncated: false,
                    server_header: None,
                    cf_ray: None,
                    location: None,
                    error: Some(te.message),
                    search_probe_url: None,
                    search_http_status: None,
                    search_access_state: None,
                    search_latency_ms: None,
                    search_error: None,
                    gateway_tested: false,
                    gateway_http_status: None,
                    gateway_access_state: None,
                    gateway_latency_ms: None,
                    gateway_error: None,
                    recommendation: String::new(),
                }
            }
        };

        // 2. Проверка поискового URL (если главная ответила, чтобы не давать ложный «доступен» при закрытом поиске)
        if let Some(probe_url) = search_probe_url_for_slug(&tracker.slug, mirror) {
            diag.search_probe_url = Some(probe_url.clone());
            let s_started = Instant::now();
            match client.get(&probe_url).headers(auth_headers(auth)).send().await {
                Ok(resp) => {
                    diag.search_latency_ms = Some(s_started.elapsed().as_millis() as u64);
                    let status = resp.status();
                    let headers = resp.headers().clone();
                    diag.search_http_status = Some(status.as_u16());
                    match read_body_prefix(resp, DIAGNOSE_BODY_PREFIX_BYTES).await {
                        Ok((bytes, _)) => {
                            let body = String::from_utf8_lossy(&bytes);
                            if !status.is_success() {
                                let te = classify_http_response(&tracker.name, status, &headers, &body);
                                diag.search_access_state = Some(te.state);
                                diag.search_error = Some(te.message);
                            } else if let Some(te) = classify_html_body(
                                &tracker.slug,
                                &tracker.name,
                                &body,
                                tracker.requires_auth,
                            ) {
                                diag.search_access_state = Some(te.state);
                                diag.search_error = Some(te.message);
                            } else {
                                diag.search_access_state = Some(AccessState::Available);
                            }
                        }
                        Err(e) => {
                            diag.search_access_state = Some(e.state);
                            diag.search_error = Some(e.message);
                        }
                    }
                }
                Err(err) => {
                    diag.search_latency_ms = Some(s_started.elapsed().as_millis() as u64);
                    let te = TransportError::from_reqwest(&err);
                    diag.search_http_status = te.http_status;
                    diag.search_access_state = Some(te.state);
                    diag.search_error = Some(te.message);
                }
            }
        }

        // 3. Проверка через настроенный External Gateway
        if let Some(ref gw_url) = auth.gateway_url {
            diag.gateway_tested = true;
            let gw_target = diag.search_probe_url.as_deref().unwrap_or(mirror.as_str());
            let gw_started = Instant::now();
            match send_via_gateway(
                gw_url,
                auth.gateway_token.as_deref(),
                GatewayMethod::Get,
                gw_target,
                auth.cookie.as_deref(),
                tracker.timeout_secs,
            )
            .await
            {
                Ok(gw_resp) => {
                    diag.gateway_latency_ms = Some(gw_started.elapsed().as_millis() as u64);
                    diag.gateway_http_status = Some(gw_resp.status.as_u16());
                    if !gw_resp.status.is_success() {
                        let te = classify_http_response(
                            &tracker.name,
                            gw_resp.status,
                            &gw_resp.headers,
                            &gw_resp.body,
                        );
                        diag.gateway_access_state = Some(te.state);
                        diag.gateway_error = Some(te.message);
                    } else if let Some(te) = classify_html_body(
                        &tracker.slug,
                        &tracker.name,
                        &gw_resp.body,
                        tracker.requires_auth,
                    ) {
                        diag.gateway_access_state = Some(te.state);
                        diag.gateway_error = Some(te.message);
                    } else {
                        diag.gateway_access_state = Some(AccessState::Available);
                    }
                }
                Err(te) => {
                    diag.gateway_latency_ms = Some(gw_started.elapsed().as_millis() as u64);
                    diag.gateway_http_status = te.http_status;
                    diag.gateway_access_state = Some(te.state);
                    diag.gateway_error = Some(te.message);
                }
            }
        }

        // Итоговое состояние с учётом проверки поиска
        let effective_state = match (diag.access_state, diag.search_access_state) {
            (AccessState::Available, Some(s)) if s != AccessState::Available => s,
            (primary, _) => primary,
        };
        diag.recommendation = recommendation_for(
            effective_state,
            diag.cf_ray.is_some(),
            diag.gateway_access_state == Some(AccessState::Available),
        );

        results.push(diag);
    }

    TrackerDiagnosticReport {
        tracker_id: tracker.id,
        slug: tracker.slug.clone(),
        name: tracker.name.clone(),
        uses_proxy: tracker
            .proxy_url
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty()),
        uses_external_gateway: auth.gateway_url.is_some(),
        has_session: tracker.session_cookie_enc.is_some(),
        has_manual_cookie: tracker.cookie_enc.is_some(),
        mirrors: results,
    }
}

fn recommendation_for(state: AccessState, has_cf: bool, gateway_ok: bool) -> String {
    if gateway_ok && state != AccessState::Available {
        return "Direct access blocked, but External Gateway succeeded — TWS will automatically route requests through the configured gateway.".to_string();
    }
    match state {
        AccessState::Available => "Mirror and search endpoint are accessible and healthy.".to_string(),
        AccessState::SessionExpired | AccessState::AuthenticationRequired => {
            "Sign in via Relogin or paste a fresh Cookie from your browser using the Cookie Import wizard.".to_string()
        }
        AccessState::CaptchaRequired => {
            "Open the mirror in your browser, complete the check manually, then paste the resulting Cookie or configure a residential/VPN proxy or External Gateway.".to_string()
        }
        AccessState::ChallengeRequired => {
            if has_cf {
                "Cloudflare anti-bot challenge detected (CF-Ray present). Configure an External Gateway, clean proxy IP, alternate mirror, or import a valid browser session Cookie.".to_string()
            } else {
                "Anti-bot JS challenge detected. Configure an External Gateway, alternate mirror, proxy, or import a browser Cookie.".to_string()
            }
        }
        AccessState::AccessDenied => {
            if has_cf {
                "HTTP 403 from Cloudflare edge — likely server IP/ASN block. Configure a per-tracker proxy, External Gateway, or alternate mirror.".to_string()
            } else {
                "HTTP 403 Access Denied — server IP or User-Agent may be blocked by the tracker; try a per-tracker proxy, External Gateway, or another mirror.".to_string()
            }
        }
        AccessState::RateLimited => {
            "HTTP 429 Too Many Requests — lower 'Rate limit / min' for this tracker and wait for cooldown.".to_string()
        }
        AccessState::NetworkError => {
            "Network/TLS connection error — verify DNS, mirror availability, TLS setting or configure a per-tracker proxy.".to_string()
        }
        AccessState::ParseError | AccessState::Unknown => {
            "Unexpected response format — inspect tracker mirror URL or update selector rules.".to_string()
        }
    }
}

/// Умный парсер импорта Cookie для мастера ручной авторизации:
/// принимает:
/// 1) Готовую строку `bb_session=abc; uid=123`
/// 2) Заголовок `Cookie: bb_session=abc; uid=123`
/// 3) Команду `curl ... -H 'cookie: ...'` или `-b '...'` из DevTools ("Copy as cURL")
/// 4) JSON-массив cookie из расширений браузера (`[{"name":"bb_session","value":"abc"}, ...]`)
pub fn normalize_imported_cookie(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    // 1. JSON array of {name, value}
    if trimmed.starts_with('[')
        && let Ok(serde_json::Value::Array(arr)) = serde_json::from_str::<serde_json::Value>(trimmed)
    {
        let pairs: Vec<String> = arr
            .iter()
            .filter_map(|item| {
                let name = item.get("name")?.as_str()?.trim();
                let value = item.get("value")?.as_str()?.trim();
                if name.is_empty() {
                    None
                } else {
                    Some(format!("{name}={value}"))
                }
            })
            .collect();
        if !pairs.is_empty() {
            return Some(pairs.join("; "));
        }
    }

    // 2. Copy as cURL (`-H 'cookie: ...'` / `-b '...'`)
    if trimmed.to_ascii_lowercase().starts_with("curl ") {
        let re_h = regex::Regex::new(r#"(?i)(?:-H|--header)\s+['"]cookie:\s*([^'"]+)['"]"#).ok()?;
        if let Some(cap) = re_h.captures(trimmed) {
            return clean_cookie_pairs(&cap[1]);
        }
        let re_b = regex::Regex::new(r#"(?i)(?:-b|--cookie)\s+['"]([^'"]+)['"]"#).ok()?;
        if let Some(cap) = re_b.captures(trimmed) {
            return clean_cookie_pairs(&cap[1]);
        }
    }

    // 3. Raw `Cookie: ...` header or direct `a=b; c=d`
    let stripped = trimmed
        .strip_prefix("Cookie:")
        .or_else(|| trimmed.strip_prefix("cookie:"))
        .unwrap_or(trimmed);
    clean_cookie_pairs(stripped)
}

fn clean_cookie_pairs(input: &str) -> Option<String> {
    let pairs: Vec<String> = input
        .split(';')
        .map(str::trim)
        .filter(|part| !part.is_empty() && part.contains('='))
        .filter(|part| {
            let k = part.split('=').next().unwrap_or("").to_ascii_lowercase();
            !matches!(
                k.as_str(),
                "path" | "domain" | "expires" | "max-age" | "samesite" | "secure" | "httponly"
            )
        })
        .map(ToOwned::to_owned)
        .collect();
    if pairs.is_empty() {
        None
    } else {
        Some(pairs.join("; "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_cookie_from_curl_json_and_raw_header() {
        assert_eq!(
            normalize_imported_cookie("Cookie: bb_session=abc123; uid=42; Path=/; HttpOnly"),
            Some("bb_session=abc123; uid=42".to_string())
        );

        let curl = r#"curl 'https://rutracker.org/forum/tracker.php' -H 'accept: text/html' -H 'cookie: bb_session=xyz; opt_js=1'"#;
        assert_eq!(
            normalize_imported_cookie(curl),
            Some("bb_session=xyz; opt_js=1".to_string())
        );

        let json = r#"[{"name":"bb_session","value":"tok9"},{"name":"uid","value":"77"}]"#;
        assert_eq!(
            normalize_imported_cookie(json),
            Some("bb_session=tok9; uid=77".to_string())
        );
    }
}
