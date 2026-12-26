use std::time::Instant;

use reqwest::Client;
use serde::Serialize;

use crate::models::TrackerConfig;
use crate::trackers::{auth_headers, TrackerAuthContext};
use crate::transport::{
    classify_html_body, classify_http_response, read_body_limited, AccessState, TransportError,
};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MirrorDiagnostic {
    pub mirror: String,
    pub reachable: bool,
    pub latency_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub http_status: Option<u16>,
    pub access_state: AccessState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_header: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cf_ray: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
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

/// Проводит расширенную диагностику доступности каждого зеркала трекера (403, TLS, редиректы, Cloudflare/CAPTCHA, сессия).
pub async fn diagnose_tracker(
    client: &Client,
    tracker: &TrackerConfig,
    auth: &TrackerAuthContext,
) -> TrackerDiagnosticReport {
    let mut results = Vec::with_capacity(tracker.mirrors.len());

    for mirror in &tracker.mirrors {
        let started = Instant::now();
        match client.get(mirror).headers(auth_headers(auth)).send().await {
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

                let snippet_bytes = read_body_limited(resp, 64 * 1024).await.unwrap_or_default();
                let body = String::from_utf8_lossy(&snippet_bytes);

                let (access_state, error) = if !status.is_success() {
                    let te = classify_http_response(&tracker.name, status, &headers, &body);
                    (te.state, Some(te.message))
                } else if let Some(te) =
                    classify_html_body(&tracker.slug, &tracker.name, &body, tracker.requires_auth)
                {
                    (te.state, Some(te.message))
                } else {
                    (AccessState::Available, None)
                };

                let recommendation = recommendation_for(access_state, cf_ray.is_some());
                results.push(MirrorDiagnostic {
                    mirror: mirror.clone(),
                    reachable: true,
                    latency_ms,
                    http_status: Some(status.as_u16()),
                    access_state,
                    server_header,
                    cf_ray,
                    location,
                    error,
                    recommendation,
                });
            }
            Err(err) => {
                let latency_ms = started.elapsed().as_millis() as u64;
                let te = TransportError::from_reqwest(&err);
                let recommendation = recommendation_for(te.state, false);
                results.push(MirrorDiagnostic {
                    mirror: mirror.clone(),
                    reachable: false,
                    latency_ms,
                    http_status: te.http_status,
                    access_state: te.state,
                    server_header: None,
                    cf_ray: None,
                    location: None,
                    error: Some(te.message),
                    recommendation,
                });
            }
        }
    }

    TrackerDiagnosticReport {
        tracker_id: tracker.id,
        slug: tracker.slug.clone(),
        name: tracker.name.clone(),
        uses_proxy: tracker
            .proxy_url
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty()),
        uses_external_gateway: tracker
            .external_gateway_url
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty()),
        has_session: tracker.session_cookie_enc.is_some(),
        has_manual_cookie: tracker.cookie_enc.is_some(),
        mirrors: results,
    }
}

fn recommendation_for(state: AccessState, has_cf: bool) -> String {
    match state {
        AccessState::Available => "Mirror is accessible and healthy.".to_string(),
        AccessState::SessionExpired | AccessState::AuthenticationRequired => {
            "Sign in via Relogin or paste a fresh Cookie from your browser using the Cookie Import wizard.".to_string()
        }
        AccessState::CaptchaRequired => {
            "Open the mirror in your browser, complete the check manually, then paste the resulting Cookie or configure a residential/VPN proxy.".to_string()
        }
        AccessState::ChallengeRequired => {
            if has_cf {
                "Cloudflare anti-bot challenge detected (CF-Ray present). Try an alternate mirror, a clean proxy IP, or import a valid browser session Cookie.".to_string()
            } else {
                "Anti-bot JS challenge detected. Try another mirror, proxy, or import a browser Cookie.".to_string()
            }
        }
        AccessState::AccessDenied => {
            if has_cf {
                "HTTP 403 from Cloudflare edge — likely server IP/ASN block. Configure a per-tracker proxy or alternate mirror.".to_string()
            } else {
                "HTTP 403 Access Denied — server IP or User-Agent may be blocked by the tracker; try a per-tracker proxy or another mirror.".to_string()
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
        let from_curl = normalize_imported_cookie(
            "curl 'https://rutracker.org/forum/tracker.php' -H 'Cookie: bb_session=xyz123; bb_ssl=1'",
        );
        assert_eq!(from_curl.as_deref(), Some("bb_session=xyz123; bb_ssl=1"));

        let from_json = normalize_imported_cookie(
            r#"[{"name":"uid","value":"42"},{"name":"pass","value":"secret"}]"#,
        );
        assert_eq!(from_json.as_deref(), Some("uid=42; pass=secret"));

        let from_hdr =
            normalize_imported_cookie("Cookie: bb_session=abc; Path=/; HttpOnly; uid=7");
        assert_eq!(from_hdr.as_deref(), Some("bb_session=abc; uid=7"));
    }
}
