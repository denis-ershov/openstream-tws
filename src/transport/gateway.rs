use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use chrono::Utc;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue};
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::security::validate_gateway_url;
use crate::transport::{AccessState, TransportError};

/// Метод запроса, передаваемый через внешний транспортный шлюз.
#[derive(Debug, Clone)]
pub enum GatewayMethod {
    Get,
    PostForm(String),
}

/// Структурированная cookie, возвращённая внешним шлюзом (с сохранением метаданных).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GatewayCookie {
    pub name: String,
    pub value: String,
    #[serde(default)]
    pub domain: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub expires: Option<i64>,
    #[serde(default)]
    pub http_only: Option<bool>,
    #[serde(default)]
    pub secure: Option<bool>,
}

/// Унифицированный ответ внешнего транспортного шлюза.
#[derive(Debug, Clone)]
pub struct GatewayHttpResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: String,
    /// Отфильтрованная строка cookie (без просроченных и без чужих доменов)
    pub cookies: Option<String>,
    /// Полные метаданные валидных cookies
    pub cookie_items: Vec<GatewayCookie>,
    /// User-Agent браузера/шлюза, к которому привязаны выданные cookies (например, `cf_clearance`)
    pub user_agent: Option<String>,
}

/// DNS-резолвер для внешнего транспортного шлюза:
/// разрешает локальные/Docker sidecar-хосты (например `gateway:8191`, `127.0.0.1`),
/// но блокирует cloud metadata и link-local адреса (`169.254.0.0/16`, `fe80::/10`, `0.0.0.0`, `metadata.google.internal`)
/// даже при DNS rebinding на домене шлюза.
#[derive(Debug, Default)]
pub struct GatewayDnsResolver;

fn is_forbidden_gateway_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_link_local() || v4.is_unspecified() || v4.is_broadcast() || v4.is_multicast()
        }
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return mapped.is_link_local()
                    || mapped.is_unspecified()
                    || mapped.is_broadcast()
                    || mapped.is_multicast();
            }
            v6.is_unspecified() || v6.is_multicast() || ((v6.segments()[0] & 0xffc0) == 0xfe80)
        }
    }
}

impl Resolve for GatewayDnsResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            let lower = host.trim().trim_end_matches('.').to_ascii_lowercase();
            if lower == "metadata.google.internal" || lower == "metadata.goog" {
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!("Gateway SSRF blocked: forbidden metadata host '{host}'"),
                ))
                    as Box<dyn std::error::Error + Send + Sync>);
            }

            let addrs: Vec<SocketAddr> =
                tokio::net::lookup_host((host.as_str(), 0)).await?.collect();
            if addrs.is_empty() {
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::AddrNotAvailable,
                    format!("Gateway DNS returned no addresses for '{host}'"),
                ))
                    as Box<dyn std::error::Error + Send + Sync>);
            }

            for addr in &addrs {
                if is_forbidden_gateway_ip(addr.ip()) {
                    return Err(Box::new(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        format!(
                            "Gateway SSRF blocked: host '{host}' resolved to link-local/metadata IP {}",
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

#[derive(Debug, Serialize)]
struct GatewayCookieItem {
    name: String,
    value: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    domain: Option<String>,
}

/// Строгий запрос, совместимый с FlareSolverr v3, Byparr и OpenStream Gateway:
/// не отправляет устаревшее поле `headers`, которое FlareSolverr v3 отклоняет.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GatewayEnvelopeRequest {
    cmd: String,
    url: String,
    max_timeout: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    post_data: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    cookies: Vec<GatewayCookieItem>,
}

#[derive(Debug, Deserialize)]
struct GatewayResponseEnvelope {
    #[serde(default)]
    status: Option<serde_json::Value>,

    #[serde(default)]
    solution: Option<GatewaySolution>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    headers: Option<HashMap<String, serde_json::Value>>,
    #[serde(default)]
    cookies: Option<serde_json::Value>,
    #[serde(default, rename = "userAgent")]
    user_agent: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GatewaySolution {
    #[serde(default)]
    status: Option<u16>,
    #[serde(default)]
    response: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    headers: Option<HashMap<String, serde_json::Value>>,
    #[serde(default)]
    cookies: Option<serde_json::Value>,
    #[serde(default)]
    user_agent: Option<String>,
}

fn shared_gateway_client() -> &'static Client {
    static CLIENT: OnceLock<Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        Client::builder()
            .connect_timeout(Duration::from_secs(8))
            .pool_max_idle_per_host(8)
            .pool_idle_timeout(Duration::from_secs(60))
            .dns_resolver(Arc::new(GatewayDnsResolver))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("OpenStream-TWS/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("external gateway http client")
    })
}

fn parse_cookie_items(cookie_header: Option<&str>, target_url: &str) -> Vec<GatewayCookieItem> {
    let Some(raw) = cookie_header.map(str::trim).filter(|s| !s.is_empty()) else {
        return Vec::new();
    };
    let domain = Url::parse(target_url)
        .ok()
        .and_then(|u| u.host_str().map(ToOwned::to_owned));
    raw.split(';')
        .map(str::trim)
        .filter_map(|part| {
            let (name, value) = part.split_once('=')?;
            let n = name.trim();
            if n.is_empty() {
                return None;
            }
            Some(GatewayCookieItem {
                name: n.to_string(),
                value: value.trim().to_string(),
                domain: domain.clone(),
            })
        })
        .collect()
}

fn cookie_domain_matches_host(cookie_domain: Option<&str>, target_host: Option<&str>) -> bool {
    let (Some(cd), Some(th)) = (cookie_domain, target_host) else {
        return true;
    };
    let clean_cd = cd.trim().trim_start_matches('.').to_ascii_lowercase();
    let clean_th = th.trim().to_ascii_lowercase();
    if clean_cd.is_empty() || clean_th.is_empty() {
        return true;
    }
    clean_th == clean_cd || clean_th.ends_with(&format!(".{clean_cd}"))
}

fn extract_cookies_checked(
    val: Option<&serde_json::Value>,
    target_url: &str,
) -> (Option<String>, Vec<GatewayCookie>) {
    let Some(v) = val else {
        return (None, Vec::new());
    };
    let target_host = Url::parse(target_url)
        .ok()
        .and_then(|u| u.host_str().map(|s| s.to_ascii_lowercase()));
    let now_ts = Utc::now().timestamp();

    match v {
        serde_json::Value::String(s) => {
            let clean = s.trim();
            if clean.is_empty() {
                (None, Vec::new())
            } else {
                let items: Vec<GatewayCookie> = clean
                    .split(';')
                    .map(str::trim)
                    .filter_map(|p| {
                        let (n, val) = p.split_once('=')?;
                        let name = n.trim();
                        if name.is_empty() {
                            None
                        } else {
                            Some(GatewayCookie {
                                name: name.to_string(),
                                value: val.trim().to_string(),
                                domain: target_host.clone(),
                                path: Some("/".to_string()),
                                expires: None,
                                http_only: None,
                                secure: None,
                            })
                        }
                    })
                    .collect();
                (Some(clean.to_string()), items)
            }
        }
        serde_json::Value::Array(arr) => {
            let mut valid_items = Vec::new();
            for item in arr {
                let Some(name) = item.get("name").and_then(|x| x.as_str()).map(str::trim) else {
                    continue;
                };
                let Some(value) = item.get("value").and_then(|x| x.as_str()).map(str::trim) else {
                    continue;
                };
                if name.is_empty() {
                    continue;
                }
                let domain = item
                    .get("domain")
                    .and_then(|x| x.as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty());
                let path = item
                    .get("path")
                    .and_then(|x| x.as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty());
                // FlareSolverr использует `expiry`, браузерные расширения — `expires` / `expirationDate`
                let expires = item
                    .get("expiry")
                    .or_else(|| item.get("expires"))
                    .or_else(|| item.get("expirationDate"))
                    .and_then(|x| x.as_i64().or_else(|| x.as_f64().map(|f| f as i64)));

                // Отсеиваем просроченные cookies (expires > 0 означает явный Unix timestamp)
                if let Some(exp) = expires
                    && exp > 0
                    && exp <= now_ts
                {
                    continue;
                }
                // Изоляция доменов: не принимаем cookies от сторонних доменов
                if !cookie_domain_matches_host(domain.as_deref(), target_host.as_deref()) {
                    continue;
                }

                valid_items.push(GatewayCookie {
                    name: name.to_string(),
                    value: value.to_string(),
                    domain,
                    path,
                    expires,
                    http_only: item.get("httpOnly").and_then(|x| x.as_bool()),
                    secure: item.get("secure").and_then(|x| x.as_bool()),
                });
            }
            if valid_items.is_empty() {
                (None, Vec::new())
            } else {
                let header = valid_items
                    .iter()
                    .map(|c| format!("{}={}", c.name, c.value))
                    .collect::<Vec<_>>()
                    .join("; ");
                (Some(header), valid_items)
            }
        }
        _ => (None, Vec::new()),
    }
}

fn map_to_header_map(raw: Option<HashMap<String, serde_json::Value>>) -> HeaderMap {
    let mut map = HeaderMap::new();
    let Some(items) = raw else {
        return map;
    };
    for (k, v) in items {
        let Ok(name) = HeaderName::from_bytes(k.to_ascii_lowercase().as_bytes()) else {
            continue;
        };
        let str_val = match v {
            serde_json::Value::String(s) => s,
            serde_json::Value::Number(n) => n.to_string(),
            serde_json::Value::Bool(b) => b.to_string(),
            _ => continue,
        };
        if let Ok(val) = HeaderValue::from_str(&str_val) {
            map.insert(name, val);
        }
    }
    map
}

/// Отправляет HTTP-запрос через настроенный разрешённый внешний транспортный шлюз (External Gateway).
/// Полностью совместим с контрактом FlareSolverr v3, Byparr и OpenStream Gateway
/// (`cmd: "request.get" | "request.post"`, `solution: { status, response, headers, cookies, userAgent }`),
/// а также с упрощённым JSON `{ status, body, headers, cookies }`.
/// Выполняет DNS-проверку шлюза (блокирует link-local/metadata), фильтрацию просроченных cookies
/// и доменную изоляцию возвращаемых cookies.
pub async fn send_via_gateway(
    gateway_url: &str,
    gateway_token: Option<&str>,
    method: GatewayMethod,
    target_url: &str,
    cookie: Option<&str>,
    timeout_secs: u64,
) -> Result<GatewayHttpResponse, TransportError> {
    let clean_gw = validate_gateway_url(gateway_url).map_err(|e| {
        TransportError::new(
            AccessState::NetworkError,
            format!("Invalid external gateway URL: {e}"),
        )
    })?;

    let clamped_timeout = timeout_secs.clamp(5, 90);
    let (cmd, post_data) = match method {
        GatewayMethod::Get => ("request.get".to_string(), None),
        GatewayMethod::PostForm(data) => ("request.post".to_string(), Some(data)),
    };

    let payload = GatewayEnvelopeRequest {
        cmd,
        url: target_url.to_string(),
        max_timeout: clamped_timeout * 1000,
        post_data,
        cookies: parse_cookie_items(cookie, target_url),
    };

    let mut req = shared_gateway_client()
        .post(&clean_gw)
        .timeout(Duration::from_secs(clamped_timeout + 5))
        .header(CONTENT_TYPE, "application/json")
        .json(&payload);

    if let Some(tok) = gateway_token.map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(auth_val) = HeaderValue::from_str(&format!("Bearer {tok}")) {
            req = req.header(AUTHORIZATION, auth_val);
        }
        if let Ok(gw_val) = HeaderValue::from_str(tok) {
            req = req.header("x-gateway-token", gw_val);
        }
    }

    let resp = req
        .send()
        .await
        .map_err(|e| TransportError::from_reqwest(&e))?;

    let gw_http_status = resp.status();
    let gw_headers = resp.headers().clone();
    let raw_bytes =
        crate::transport::client::read_body_limited(resp, crate::transport::MAX_HTML_BYTES)
            .await
            .map_err(|e| {
                TransportError::new(
                    AccessState::ParseError,
                    format!("External gateway body error: {e}"),
                )
            })?;

    let raw_text = String::from_utf8_lossy(&raw_bytes).to_string();

    if !gw_http_status.is_success() {
        return Err(TransportError::new(
            AccessState::NetworkError,
            format!("HTTP {} от шлюза", gw_http_status.as_u16()),
        )
        .with_status(gw_http_status.as_u16()));
    }

    parse_gateway(&raw_text, gw_http_status, gw_headers, target_url)
}

fn parse_gateway(
    raw_text: &str,
    gw_http_status: StatusCode,
    gw_headers: HeaderMap,
    target_url: &str,
) -> Result<GatewayHttpResponse, TransportError> {
    let malformed = || TransportError::new(AccessState::ParseError, "Некорректный ответ шлюза");
    let checked_status = |code: Option<u16>| {
        code.filter(|c| (200..=599).contains(c))
            .and_then(|c| StatusCode::from_u16(c).ok())
            .ok_or_else(malformed)
    };
    // Пробуем разобрать стандартный JSON-конверт внешнего шлюза
    if let Ok(env) = serde_json::from_str::<GatewayResponseEnvelope>(raw_text) {
        if let Some(serde_json::Value::String(st)) = &env.status
            && st.eq_ignore_ascii_case("error")
        {
            return Err(TransportError::new(
                AccessState::NetworkError,
                "Шлюз сообщил об ошибке",
            ));
        }
        if let Some(sol) = env.solution {
            if env.status.as_ref().and_then(|v| v.as_str()) != Some("ok") {
                return Err(malformed());
            }
            let status = checked_status(sol.status)?;
            let body = sol.response.or(sol.body).unwrap_or_default();
            if status.is_success() && body.trim().is_empty() {
                return Err(malformed());
            }
            let headers = map_to_header_map(sol.headers);
            let (cookies, cookie_items) = extract_cookies_checked(sol.cookies.as_ref(), target_url);
            return Ok(GatewayHttpResponse {
                status,
                headers,
                body,
                cookies,
                cookie_items,
                user_agent: sol.user_agent.filter(|s| !s.trim().is_empty()),
            });
        }

        // Вариант 2: плоский JSON `{ "status": 200, "body": "...", "headers": {...}, "cookies": ... }`
        if let Some(body) = env.body {
            let code = env
                .status
                .as_ref()
                .and_then(|v| v.as_u64())
                .and_then(|n| u16::try_from(n).ok());
            let status = checked_status(code)?;
            if status.is_success() && body.trim().is_empty() {
                return Err(malformed());
            }
            let headers = map_to_header_map(env.headers);
            let (cookies, cookie_items) = extract_cookies_checked(env.cookies.as_ref(), target_url);
            return Ok(GatewayHttpResponse {
                status,
                headers,
                body,
                cookies,
                cookie_items,
                user_agent: env.user_agent.filter(|s| !s.trim().is_empty()),
            });
        }
    }

    if !raw_text.trim_start().starts_with('<')
        || gw_headers
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|s| s.contains("json"))
    {
        return Err(malformed());
    }
    // Вариант 3: шлюз вернул сырой HTML напрямую
    Ok(GatewayHttpResponse {
        status: gw_http_status,
        headers: gw_headers,
        body: raw_text.to_owned(),
        cookies: None,
        cookie_items: Vec::new(),
        user_agent: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::extract::Json;
    use axum::http::HeaderMap as AxumHeaders;
    use axum::routing::post;

    #[test]
    fn invalid_envelopes_never_become_success() {
        let parse =
            |raw| parse_gateway(raw, StatusCode::OK, HeaderMap::new(), "https://example.org");
        for raw in [
            "",
            "{}",
            "bad json",
            r#"{"status":"ok","solution":{}}"#,
            r#"{"status":999,"body":"invalid"}"#,
            r#"{"status":"ok","solution":{"status":200}}"#,
        ] {
            assert_eq!(parse(raw).unwrap_err().state, AccessState::ParseError);
        }
        let err = parse(r#"{"status":"error","message":"private"}"#).unwrap_err();
        assert!(!err.message.contains("private"));
        assert_eq!(
            parse(r#"{"status":403,"body":"forbidden"}"#)
                .unwrap()
                .status,
            StatusCode::FORBIDDEN
        );
    }

    #[tokio::test]
    async fn flaresolverr_v3_contract_filters_expired_and_foreign_cookies_and_captures_ua() {
        async fn mock_flaresolverr(
            headers: AxumHeaders,
            Json(body): Json<serde_json::Value>,
        ) -> Json<serde_json::Value> {
            assert_eq!(
                headers.get("authorization").and_then(|v| v.to_str().ok()),
                Some("Bearer secret-gw-tok")
            );
            // FlareSolverr v3 отвергает поле `headers` — проверяем, что его нет
            assert!(body.get("headers").is_none());
            let cmd = body["cmd"].as_str().unwrap_or("");
            let url = body["url"].as_str().unwrap_or("");
            let post_data = body["postData"].as_str().unwrap_or("");
            let future_exp = Utc::now().timestamp() + 3600;
            let past_exp = Utc::now().timestamp() - 600;
            Json(serde_json::json!({
                "status": "ok",
                "message": "Challenge solved!",
                "startTimestamp": 1735200000000_i64,
                "endTimestamp": 1735200002500_i64,
                "version": "3.3.21",
                "solution": {
                    "url": url,
                    "status": 200,
                    "response": format!("<html>ok:{cmd}:{url}:{post_data}</html>"),
                    "headers": { "server": "cloudflare" },
                    "cookies": [
                        { "name": "cf_clearance", "value": "tok123", "domain": ".example.org", "path": "/", "expiry": future_exp, "httpOnly": true, "secure": true },
                        { "name": "expired_tok", "value": "old", "domain": ".example.org", "expiry": past_exp },
                        { "name": "foreign_tok", "value": "leak", "domain": ".evil.net", "expiry": future_exp },
                        { "name": "bb_session", "value": "sess456", "domain": "example.org" }
                    ],
                    "userAgent": "Mozilla/5.0 Chrome/131.0.0.0 GatewayUA"
                }
            }))
        }

        let app = Router::new().route("/v1", post(mock_flaresolverr));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let gw_url = format!("http://{addr}/v1");
        let res = send_via_gateway(
            &gw_url,
            Some("secret-gw-tok"),
            GatewayMethod::Get,
            "https://example.org/search",
            Some("uid=1"),
            10,
        )
        .await
        .unwrap();

        assert_eq!(res.status, StatusCode::OK);
        assert!(
            res.body
                .contains("ok:request.get:https://example.org/search")
        );
        // Просроченная и чужая cookie отфильтрованы!
        assert_eq!(
            res.cookies.as_deref(),
            Some("cf_clearance=tok123; bb_session=sess456")
        );
        assert_eq!(res.cookie_items.len(), 2);
        assert_eq!(
            res.user_agent.as_deref(),
            Some("Mozilla/5.0 Chrome/131.0.0.0 GatewayUA")
        );

        let post_res = send_via_gateway(
            &gw_url,
            Some("secret-gw-tok"),
            GatewayMethod::PostForm("nm=dune&o=1".to_string()),
            "https://example.org/tracker.php",
            None,
            10,
        )
        .await
        .unwrap();
        assert!(
            post_res
                .body
                .contains("ok:request.post:https://example.org/tracker.php:nm=dune&o=1")
        );

        server.abort();
    }

    #[tokio::test]
    async fn blocks_cloud_metadata_gateway_url() {
        let err = send_via_gateway(
            "http://169.254.169.254/latest/meta-data",
            None,
            GatewayMethod::Get,
            "https://example.org",
            None,
            5,
        )
        .await
        .unwrap_err();
        assert_eq!(err.state, AccessState::NetworkError);
        assert!(err.message.contains("link-local") || err.message.contains("Invalid"));
    }
}
