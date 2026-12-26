use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Duration;

use reqwest::header::{HeaderMap, HeaderName, HeaderValue, AUTHORIZATION, CONTENT_TYPE};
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

/// Унифицированный ответ внешнего транспортного шлюза.
#[derive(Debug, Clone)]
pub struct GatewayHttpResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: String,
    pub cookies: Option<String>,
    pub user_agent: Option<String>,
}

#[derive(Debug, Serialize)]
struct GatewayCookieItem {
    name: String,
    value: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    domain: Option<String>,
}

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
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    headers: HashMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct GatewayResponseEnvelope {
    #[serde(default)]
    status: Option<serde_json::Value>,
    #[serde(default)]
    message: Option<String>,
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

fn extract_cookies_value(val: Option<&serde_json::Value>) -> Option<String> {
    let v = val?;
    match v {
        serde_json::Value::String(s) => {
            let clean = s.trim();
            if clean.is_empty() {
                None
            } else {
                Some(clean.to_string())
            }
        }
        serde_json::Value::Array(arr) => {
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
            if pairs.is_empty() {
                None
            } else {
                Some(pairs.join("; "))
            }
        }
        _ => None,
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
/// Поддерживает стандартный JSON-контракт шлюзов (`cmd: "request.get" | "request.post"`,
/// `solution: { status, response, headers, cookies, userAgent }`), а также упрощённый JSON `{ status, body, headers, cookies }`.
pub async fn send_via_gateway(
    gateway_url: &str,
    gateway_token: Option<&str>,
    method: GatewayMethod,
    target_url: &str,
    cookie: Option<&str>,
    timeout_secs: u64,
) -> Result<GatewayHttpResponse, TransportError> {
    let clean_gw = validate_gateway_url(gateway_url)
        .map_err(|e| TransportError::new(AccessState::NetworkError, format!("Invalid external gateway URL: {e}")))?;

    let clamped_timeout = timeout_secs.clamp(5, 90);
    let mut extra_headers = HashMap::new();
    extra_headers.insert(
        "Accept-Language".to_string(),
        "ru-RU,ru;q=0.9,en-US;q=0.8,en;q=0.7".to_string(),
    );

    let (cmd, post_data) = match method {
        GatewayMethod::Get => ("request.get".to_string(), None),
        GatewayMethod::PostForm(data) => {
            extra_headers.insert(
                "Content-Type".to_string(),
                "application/x-www-form-urlencoded".to_string(),
            );
            ("request.post".to_string(), Some(data))
        }
    };

    let payload = GatewayEnvelopeRequest {
        cmd,
        url: target_url.to_string(),
        max_timeout: clamped_timeout * 1000,
        post_data,
        cookies: parse_cookie_items(cookie, target_url),
        headers: extra_headers,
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
        .map_err(|e| {
            TransportError::new(
                AccessState::NetworkError,
                format!("External gateway request failed: {e}"),
            )
        })?;

    let gw_http_status = resp.status();
    let gw_headers = resp.headers().clone();
    let raw_bytes = crate::transport::client::read_body_limited(resp, crate::transport::MAX_HTML_BYTES)
        .await
        .map_err(|e| {
            TransportError::new(
                AccessState::ParseError,
                format!("External gateway body error: {e}"),
            )
        })?;

    let raw_text = String::from_utf8_lossy(&raw_bytes).to_string();

    if !gw_http_status.is_success() {
        let detail = serde_json::from_str::<GatewayResponseEnvelope>(&raw_text)
            .ok()
            .and_then(|env| env.message)
            .unwrap_or_else(|| raw_text.chars().take(240).collect());
        return Err(TransportError::new(
            AccessState::NetworkError,
            format!("External gateway HTTP {}: {detail}", gw_http_status.as_u16()),
        )
        .with_status(gw_http_status.as_u16()));
    }

    // Пробуем разобрать стандартный JSON-конверт внешнего шлюза
    if let Ok(env) = serde_json::from_str::<GatewayResponseEnvelope>(&raw_text) {
        // Ошибка уровня шлюза (`{"status": "error", "message": "..."}`)
        if let Some(serde_json::Value::String(st)) = &env.status
            && st.eq_ignore_ascii_case("error")
        {
            let msg = env
                .message
                .unwrap_or_else(|| "External gateway returned error status".to_string());
            return Err(TransportError::new(
                AccessState::NetworkError,
                format!("External gateway error: {msg}"),
            ));
        }

        // Вариант 1: конверт с полем `solution` (FlareSolverr / OpenStream Gateway совместимый)
        if let Some(sol) = env.solution {
            let code = sol.status.unwrap_or(200);
            let status = StatusCode::from_u16(code).unwrap_or(StatusCode::OK);
            let body = sol.response.or(sol.body).unwrap_or_default();
            let headers = map_to_header_map(sol.headers);
            let cookies = extract_cookies_value(sol.cookies.as_ref());
            return Ok(GatewayHttpResponse {
                status,
                headers,
                body,
                cookies,
                user_agent: sol.user_agent,
            });
        }

        // Вариант 2: плоский JSON `{ "status": 200, "body": "...", "headers": {...}, "cookies": ... }`
        if let Some(body) = env.body {
            let code = env
                .status
                .as_ref()
                .and_then(|v| v.as_u64())
                .and_then(|n| u16::try_from(n).ok())
                .unwrap_or(200);
            let status = StatusCode::from_u16(code).unwrap_or(StatusCode::OK);
            let headers = map_to_header_map(env.headers);
            let cookies = extract_cookies_value(env.cookies.as_ref());
            return Ok(GatewayHttpResponse {
                status,
                headers,
                body,
                cookies,
                user_agent: env.user_agent,
            });
        }
    }

    // Вариант 3: шлюз вернул сырой HTML напрямую
    Ok(GatewayHttpResponse {
        status: gw_http_status,
        headers: gw_headers,
        body: raw_text,
        cookies: None,
        user_agent: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::extract::Json;
    use axum::http::HeaderMap as AxumHeaders;
    use axum::routing::post;
    use axum::Router;

    #[tokio::test]
    async fn sends_get_and_post_requests_through_external_gateway_and_extracts_cookies() {
        async fn mock_gw(
            headers: AxumHeaders,
            Json(body): Json<serde_json::Value>,
        ) -> Json<serde_json::Value> {
            let auth = headers
                .get("authorization")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            assert_eq!(auth, "Bearer secret-gw-tok");
            let cmd = body["cmd"].as_str().unwrap_or("");
            let url = body["url"].as_str().unwrap_or("");
            let post_data = body["postData"].as_str().unwrap_or("");
            Json(serde_json::json!({
                "status": "ok",
                "solution": {
                    "status": 200,
                    "response": format!("<html>ok:{cmd}:{url}:{post_data}</html>"),
                    "headers": { "server": "nginx" },
                    "cookies": [
                        { "name": "cf_clearance", "value": "tok123" },
                        { "name": "bb_session", "value": "sess456" }
                    ],
                    "userAgent": "Mozilla/5.0"
                }
            }))
        }

        let app = Router::new().route("/v1", post(mock_gw));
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
        assert!(res.body.contains("ok:request.get:https://example.org/search"));
        assert_eq!(
            res.cookies.as_deref(),
            Some("cf_clearance=tok123; bb_session=sess456")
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
        assert!(post_res.body.contains("ok:request.post:https://example.org/tracker.php:nm=dune&o=1"));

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
