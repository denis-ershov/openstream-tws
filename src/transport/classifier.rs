use std::fmt;

use chrono::{DateTime, Utc};
use reqwest::StatusCode;
use reqwest::header::{HeaderMap, RETRY_AFTER};
use serde::{Deserialize, Serialize};

/// Типизированное состояние доступа к трекеру (Adaptive Transport Engine).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccessState {
    #[default]
    Unknown,
    Available,
    AuthenticationRequired,
    SessionExpired,
    RateLimited,
    CaptchaRequired,
    ChallengeRequired,
    AccessDenied,
    NetworkError,
    ParseError,
}

impl AccessState {
    /// Приоритет диагностической значимости при переборе зеркал.
    /// Содержательные ошибки (капча, протухшая сессия, 429, 403) важнее сетевого сбоя резервного зеркала.
    pub fn diagnostic_priority(self) -> u8 {
        match self {
            Self::CaptchaRequired => 90,
            Self::ChallengeRequired => 85,
            Self::SessionExpired => 80,
            Self::AuthenticationRequired => 75,
            Self::RateLimited => 70,
            Self::AccessDenied => 60,
            Self::ParseError => 40,
            Self::NetworkError => 20,
            Self::Unknown => 10,
            Self::Available => 0,
        }
    }

    /// Требует ли данное состояние внимания пользователя (ручной cookie, перелогин или пауза).
    pub fn needs_manual_attention(self) -> bool {
        matches!(
            self,
            Self::AuthenticationRequired
                | Self::SessionExpired
                | Self::CaptchaRequired
                | Self::ChallengeRequired
                | Self::RateLimited
        )
    }
}

/// Структурированная ошибка транспортного слоя (вместо плоских строк).
#[derive(Debug, Clone)]
pub struct TransportError {
    pub state: AccessState,
    pub http_status: Option<u16>,
    pub retry_after_secs: Option<u64>,
    pub message: String,
}

impl TransportError {
    pub fn new(state: AccessState, message: impl Into<String>) -> Self {
        Self {
            state,
            http_status: None,
            retry_after_secs: None,
            message: message.into(),
        }
    }

    pub fn with_status(mut self, status: u16) -> Self {
        self.http_status = Some(status);
        self
    }

    pub fn with_retry_after(mut self, secs: u64) -> Self {
        self.retry_after_secs = Some(secs);
        self
    }

    pub fn from_reqwest(err: &reqwest::Error) -> Self {
        let msg = if err.is_timeout() {
            "Истекло время ожидания"
        } else if err.is_connect() {
            "Ошибка соединения"
        } else if err.is_redirect() {
            "Недопустимое перенаправление"
        } else {
            "Ошибка HTTP"
        }
        .to_owned();
        Self {
            state: AccessState::NetworkError,
            http_status: err.status().map(|s| s.as_u16()),
            retry_after_secs: None,
            message: msg,
        }
    }

    /// Извлекает `TransportError` из `anyhow::Error`, либо классифицирует по цепочке ошибок.
    pub fn from_anyhow(err: &anyhow::Error) -> Self {
        if let Some(te) = err.downcast_ref::<TransportError>() {
            return te.clone();
        }
        if let Some(re) = err.downcast_ref::<reqwest::Error>() {
            return Self::from_reqwest(re);
        }
        let msg = err.to_string();
        let lower = msg.to_lowercase();
        let state =
            if lower.contains("captcha") || lower.contains("капч") || lower.contains("/ban_free/")
            {
                AccessState::CaptchaRequired
            } else if lower.contains("session expired") {
                AccessState::SessionExpired
            } else if lower.contains("requires username") || lower.contains("login rejected") {
                AccessState::AuthenticationRequired
            } else if lower.contains("429") || lower.contains("rate limit") {
                AccessState::RateLimited
            } else if lower.contains("403") {
                AccessState::AccessDenied
            } else {
                AccessState::NetworkError
            };
        Self {
            state,
            http_status: None,
            retry_after_secs: None,
            message: msg,
        }
    }
}

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for TransportError {}

/// Разбирает заголовок `Retry-After` (целое число секунд или RFC2822 HTTP-date).
pub fn parse_retry_after(headers: &HeaderMap) -> Option<u64> {
    let raw = headers.get(RETRY_AFTER)?.to_str().ok()?.trim();
    if let Ok(secs) = raw.parse::<u64>() {
        return Some(secs.clamp(5, 3600));
    }
    if let Ok(dt) = DateTime::parse_from_rfc2822(raw) {
        let diff = dt
            .with_timezone(&Utc)
            .signed_duration_since(Utc::now())
            .num_seconds();
        if diff > 0 {
            return Some((diff as u64).clamp(5, 3600));
        }
    }
    None
}

/// Классифицирует неуспешный HTTP-статус с учётом заголовков и фрагмента тела.
pub fn classify_http_response(
    tracker_name: &str,
    status: StatusCode,
    headers: &HeaderMap,
    body_snippet: &str,
) -> TransportError {
    let code = status.as_u16();
    let lower_body = body_snippet.to_lowercase();

    if status == StatusCode::TOO_MANY_REQUESTS {
        let retry = parse_retry_after(headers).unwrap_or(60);
        return TransportError::new(
            AccessState::RateLimited,
            format!("{tracker_name} HTTP 429 (rate limited, retry after {retry}s)"),
        )
        .with_status(code)
        .with_retry_after(retry);
    }

    if status == StatusCode::UNAUTHORIZED {
        return TransportError::new(
            AccessState::SessionExpired,
            format!("{tracker_name} HTTP 401 (authentication required)"),
        )
        .with_status(code);
    }

    let cf_mitigated = headers
        .get("cf-mitigated")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.to_ascii_lowercase().contains("challenge"))
        .unwrap_or(false);

    if cf_mitigated || has_challenge_markers(&lower_body) {
        return TransportError::new(
            AccessState::ChallengeRequired,
            format!(
                "{tracker_name} HTTP {code} ({})",
                if cf_mitigated {
                    "cf-mitigated: challenge"
                } else {
                    "признаки проверки в HTML"
                }
            ),
        )
        .with_status(code);
    }

    if has_captcha_markers(&lower_body) {
        return TransportError::new(
            AccessState::CaptchaRequired,
            format!("{tracker_name} HTTP {code} (CAPTCHA required)"),
        )
        .with_status(code);
    }

    if status == StatusCode::SERVICE_UNAVAILABLE {
        let retry = parse_retry_after(headers).unwrap_or(60);
        return TransportError::new(
            AccessState::NetworkError,
            format!("{tracker_name} HTTP 503 — сервис временно недоступен"),
        )
        .with_status(code)
        .with_retry_after(retry);
    }

    if status == StatusCode::FORBIDDEN {
        return TransportError::new(
            AccessState::AccessDenied,
            format!("{tracker_name} HTTP 403 (access denied)"),
        )
        .with_status(code);
    }

    TransportError::new(
        AccessState::NetworkError,
        format!("{tracker_name} HTTP {code}"),
    )
    .with_status(code)
}

/// Классифицирует HTML-страницу, вернувшуюся с HTTP 200 (капча, JS-челлендж, протухшая сессия).
/// Чтобы исключить ложные срабатывания на обычных страницах (например, Turnstile в форме комментариев
/// или бейдж DDoS-Guard в футере), общие маркеры челленджа и капчи проверяются только на страницах-заглушках
/// без признаков нормальной выдачи трекера.
pub fn classify_html_body(
    tracker_slug: &str,
    tracker_name: &str,
    html: &str,
    requires_auth: bool,
) -> Option<TransportError> {
    let lower = html.to_lowercase();

    // 1. Точная сигнатура антибот-страницы torrent.by (/ban_free/)
    if html.contains("/ban_free/") || html.contains("captcha_no_bd.png") {
        return Some(
            TransportError::new(
                AccessState::CaptchaRequired,
                format!(
                    "{tracker_name} запросил капчу (/ban_free/) для текущего IP — откройте сайт в браузере или укажите прокси/cookie в настройках трекера"
                ),
            )
            .with_status(200),
        );
    }

    // 2. Детекторы протухших сессий и капчи для трекеров с авторизацией
    if tracker_slug == "rutracker" && html.contains("cap_sid") && !html.contains("tor-tbl") {
        return Some(
            TransportError::new(
                AccessState::CaptchaRequired,
                "RuTracker запрашивает CAPTCHA при входе — импортируйте cookie bb_session из браузера",
            )
            .with_status(200),
        );
    }

    if tracker_slug == "rutracker" && html.contains("login_username") && !html.contains("tor-tbl") {
        return Some(
            TransportError::new(
                AccessState::SessionExpired,
                "RuTracker session expired (login required)",
            )
            .with_status(200),
        );
    }

    if tracker_slug == "kinozal"
        && (html.contains("action=\"/takelogin.php\"") || html.contains("action=\"takelogin.php\""))
        && !html.contains("details.php?")
    {
        return Some(
            TransportError::new(
                AccessState::SessionExpired,
                "Kinozal session expired (login required)",
            )
            .with_status(200),
        );
    }

    if tracker_slug == "riperam"
        && html.contains("ucp.php?mode=login")
        && html.contains("name=\"password\"")
        && !html.contains("topictitle")
    {
        return Some(
            TransportError::new(
                AccessState::SessionExpired,
                "RiperAM session expired (login required)",
            )
            .with_status(200),
        );
    }

    if requires_auth
        && tracker_slug == "selezen"
        && html.contains("name=\"login_password\"")
        && !html.contains("div class=\"card\"")
    {
        return Some(
            TransportError::new(
                AccessState::SessionExpired,
                "seleZen session expired (login required)",
            )
            .with_status(200),
        );
    }

    // 3. Проверка interstitial-страниц (JS challenge / CAPTCHA) на HTTP 200:
    // срабатывает только если страница НЕ содержит признаков нормальной выдачи трекера.
    if !looks_like_normal_tracker_page(&lower) {
        if has_interstitial_challenge(&lower) {
            return Some(
                TransportError::new(
                    AccessState::ChallengeRequired,
                    format!("{tracker_name} вернул страницу JS/anti-bot проверки"),
                )
                .with_status(200),
            );
        }
        if has_captcha_markers(&lower) {
            return Some(
                TransportError::new(
                    AccessState::CaptchaRequired,
                    format!("{tracker_name} запросил CAPTCHA (HTTP 200)"),
                )
                .with_status(200),
            );
        }
    }

    None
}

/// Проверяет, содержит ли HTML признаки обычной выдачи трекера (раздачи/таблицы/ссылки).
fn looks_like_normal_tracker_page(lower: &str) -> bool {
    lower.contains("magnet:?xt=")
        || lower.contains("viewtopic.php?t=")
        || lower.contains("details.php?id=")
        || lower.contains("download.php?id=")
        || lower.contains("id=\"tor-tbl\"")
        || lower.contains("class=\"ttable_col")
        || lower.contains("class=\"topictitle\"")
        || lower.contains("href=\"/torrent/")
        || lower.contains("class=\"card\"")
}

fn has_challenge_markers(lower: &str) -> bool {
    lower.contains("cdn-cgi/challenge-platform")
        || lower.contains("cf-browser-verification")
        || lower.contains("challenges.cloudflare.com/turnstile")
        || (lower.contains("just a moment...") && lower.contains("cloudflare"))
        || lower.contains("ddos-guard")
}

/// Более строгий детектор JS-челленджа для страниц с HTTP 200 (интерстициал-заглушка).
fn has_interstitial_challenge(lower: &str) -> bool {
    lower.contains("<title>just a moment")
        || lower.contains("<title>attention required")
        || lower.contains("<title>ddos-guard")
        || lower.contains("cf-browser-verification")
        || (lower.contains("cdn-cgi/challenge-platform") && lower.len() < 96 * 1024)
        || (lower.contains("ddos-guard") && lower.contains("checking your browser"))
        || (lower.contains("challenges.cloudflare.com/turnstile") && lower.len() < 48 * 1024)
}

fn has_captcha_markers(lower: &str) -> bool {
    lower.contains("/ban_free/")
        || lower.contains("captcha_no_bd.png")
        || lower.contains("g-recaptcha")
        || lower.contains("h-captcha")
        || lower.contains("cap_sid")
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::HeaderValue;

    #[test]
    fn unavailable_respects_retry_after_without_masking_challenges() {
        let mut headers = HeaderMap::new();
        for (value, expected) in [("invalid", 60), ("1800", 1800), ("99999", 3600)] {
            headers.insert(RETRY_AFTER, value.parse().unwrap());
            let err = classify_http_response("test", StatusCode::SERVICE_UNAVAILABLE, &headers, "");
            assert_eq!(err.http_status, Some(503));
            assert_eq!(err.state, AccessState::NetworkError);
            assert_eq!(err.retry_after_secs, Some(expected));
        }
        headers.insert("cf-mitigated", HeaderValue::from_static("challenge"));
        assert_eq!(
            classify_http_response("test", StatusCode::SERVICE_UNAVAILABLE, &headers, "").state,
            AccessState::ChallengeRequired
        );
    }

    #[test]
    fn classifies_429_with_retry_after() {
        let mut headers = HeaderMap::new();
        headers.insert(RETRY_AFTER, HeaderValue::from_static("120"));
        let err = classify_http_response("RuTor", StatusCode::TOO_MANY_REQUESTS, &headers, "");
        assert_eq!(err.state, AccessState::RateLimited);
        assert_eq!(err.http_status, Some(429));
        assert_eq!(err.retry_after_secs, Some(120));
    }

    #[test]
    fn distinguishes_403_challenge_vs_access_denied() {
        let mut cf_headers = HeaderMap::new();
        cf_headers.insert("cf-mitigated", HeaderValue::from_static("challenge"));
        let cf_err = classify_http_response("RuTor", StatusCode::FORBIDDEN, &cf_headers, "");
        assert_eq!(cf_err.state, AccessState::ChallengeRequired);

        let plain_err = classify_http_response(
            "BigFANGroup",
            StatusCode::FORBIDDEN,
            &HeaderMap::new(),
            "<html><body>403 Forbidden</body></html>",
        );
        assert_eq!(plain_err.state, AccessState::AccessDenied);
        assert_eq!(plain_err.http_status, Some(403));
    }

    #[test]
    fn classifies_session_expired_and_captcha_html_without_false_positives() {
        let rt = classify_html_body(
            "rutracker",
            "RuTracker.org",
            "<form><input name=\"login_username\"></form>",
            true,
        )
        .unwrap();
        assert_eq!(rt.state, AccessState::SessionExpired);

        let rt_cap = classify_html_body(
            "rutracker",
            "RuTracker.org",
            "<form><input name=\"login_username\"><input name=\"cap_sid\" value=\"123\"></form>",
            true,
        )
        .unwrap();
        assert_eq!(rt_cap.state, AccessState::CaptchaRequired);

        let tb = classify_html_body(
            "torrentby",
            "torrent.by",
            "<form action=\"/ban_free/\"><img src=\"captcha_no_bd.png\"></form>",
            false,
        )
        .unwrap();
        assert_eq!(tb.state, AccessState::CaptchaRequired);

        // Общая CAPTCHA на странице с HTTP 200 без раздач -> CaptchaRequired
        let cap200 = classify_html_body(
            "nnmclub",
            "NoNaMe Club",
            "<html><body><div class=\"g-recaptcha\"></div></body></html>",
            false,
        )
        .unwrap();
        assert_eq!(cap200.state, AccessState::CaptchaRequired);

        // Обычная страница выдачи с упоминанием DDoS-Guard/Turnstile в футере НЕ даёт ложного срабатывания
        let normal = r#"
        <html><body>
          <table><tr><td><a href="magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567">M</a>
          <a href="/torrent/1/dune">Dune</a></td></tr></table>
          <footer>Protected by ddos-guard &amp; challenges.cloudflare.com/turnstile</footer>
        </body></html>"#;
        assert!(classify_html_body("rutor", "RuTor", normal, false).is_none());

        // Реальный Cloudflare interstitial на HTTP 200 -> ChallengeRequired
        let cf_interstitial = "<html><head><title>Just a moment...</title></head><body><script src=\"/cdn-cgi/challenge-platform/h/b/orchestrate\"></script></body></html>";
        assert_eq!(
            classify_html_body("riperam", "RiperAM", cf_interstitial, false)
                .unwrap()
                .state,
            AccessState::ChallengeRequired
        );
    }
}
