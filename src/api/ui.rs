use std::sync::OnceLock;

use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, ETAG};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use rust_embed::Embed;
use sha2::{Digest, Sha256};

#[derive(Embed)]
#[folder = "ui/"]
struct UiAssets;

/// Короткий детерминированный хэш встроенных UI-ассетов для cache-busting (обходит кеш браузера и Cloudflare).
pub fn asset_version() -> &'static str {
    static VER: OnceLock<String> = OnceLock::new();
    VER.get_or_init(|| {
        let mut hasher = Sha256::new();
        hasher.update(env!("CARGO_PKG_VERSION").as_bytes());
        for name in [
            "index.html",
            "app.css",
            "app.js",
            "theme-init.js",
            "favicon.svg",
        ] {
            if let Some(file) = UiAssets::get(name) {
                hasher.update(name.as_bytes());
                hasher.update(file.data.as_ref());
            }
        }
        let digest = hex::encode(hasher.finalize());
        format!("{}-{}", env!("CARGO_PKG_VERSION"), &digest[..8])
    })
}

pub async fn index() -> Response {
    serve_index_html()
}

pub async fn fallback_asset(uri: Uri) -> Response {
    let trimmed = uri.path().trim_start_matches('/');
    if !trimmed.is_empty() && UiAssets::get(trimmed).is_some() {
        let is_versioned = uri
            .query()
            .map(|q| {
                q.split('&')
                    .any(|pair| pair == format!("v={}", asset_version()))
            })
            .unwrap_or(false);
        serve_static_file(trimmed, is_versioned)
    } else if trimmed.starts_with("api/") || trimmed.starts_with("torznab/") {
        (StatusCode::NOT_FOUND, "Not found").into_response()
    } else {
        serve_index_html()
    }
}

fn serve_index_html() -> Response {
    match UiAssets::get("index.html") {
        Some(content) => {
            let ver = asset_version();
            let html = String::from_utf8_lossy(content.data.as_ref()).replace("{{V}}", ver);
            let mut headers = HeaderMap::new();
            headers.insert(
                CONTENT_TYPE,
                HeaderValue::from_static("text/html; charset=utf-8"),
            );
            // HTML никогда не кешируется Cloudflare/браузером, чтобы всегда ссылаться на свежую версию ассетов
            headers.insert(
                CACHE_CONTROL,
                HeaderValue::from_static("no-store, no-cache, must-revalidate"),
            );
            (StatusCode::OK, headers, html).into_response()
        }
        None => (StatusCode::NOT_FOUND, "Not found").into_response(),
    }
}

fn serve_static_file(path: &str, is_versioned: bool) -> Response {
    match UiAssets::get(path) {
        Some(content) => {
            let mime = mime_guess::from_path(path).first_or_octet_stream();
            let mut headers = HeaderMap::new();
            let ct = if path.ends_with(".css") || path.ends_with(".js") || path.ends_with(".svg") {
                format!("{}; charset=utf-8", mime.as_ref())
            } else {
                mime.as_ref().to_string()
            };
            if let Ok(val) = HeaderValue::from_str(&ct) {
                headers.insert(CONTENT_TYPE, val);
            }
            if let Ok(etag) = HeaderValue::from_str(&format!("\"{}\"", asset_version())) {
                headers.insert(ETAG, etag);
            }
            let cc = if is_versioned {
                "public, max-age=31536000, immutable"
            } else {
                "no-cache, must-revalidate"
            };
            headers.insert(CACHE_CONTROL, HeaderValue::from_static(cc));
            (StatusCode::OK, headers, content.data.into_owned()).into_response()
        }
        None => (StatusCode::NOT_FOUND, "Not found").into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn index_html_replaces_asset_version_and_disables_cache() {
        let resp = index().await;
        assert_eq!(resp.status(), StatusCode::OK);
        let cc = resp
            .headers()
            .get(CACHE_CONTROL)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        assert!(cc.contains("no-store"));
        let body = axum::body::to_bytes(resp.into_body(), 256 * 1024)
            .await
            .unwrap();
        let text = String::from_utf8_lossy(&body);
        assert!(!text.contains("{{V}}"));
        assert!(text.contains(&format!("/app.css?v={}", asset_version())));
        assert!(text.contains(&format!("/app.js?v={}", asset_version())));
        assert!(text.contains(&format!("/favicon.svg?v={}", asset_version())));
    }

    #[tokio::test]
    async fn versioned_asset_is_immutable_and_spa_route_returns_index() {
        let v = asset_version();
        let css_uri: Uri = format!("/app.css?v={v}").parse().unwrap();
        let css_resp = fallback_asset(css_uri).await;
        assert_eq!(css_resp.status(), StatusCode::OK);
        assert_eq!(
            css_resp.headers().get(CACHE_CONTROL).unwrap(),
            "public, max-age=31536000, immutable"
        );

        let spa_uri: Uri = "/trackers".parse().unwrap();
        let spa_resp = fallback_asset(spa_uri).await;
        assert_eq!(spa_resp.status(), StatusCode::OK);
        assert!(
            spa_resp
                .headers()
                .get(CONTENT_TYPE)
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("text/html")
        );
    }
}
