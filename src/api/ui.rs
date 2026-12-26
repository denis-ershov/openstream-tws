use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use rust_embed::Embed;

#[derive(Embed)]
#[folder = "ui/"]
struct UiAssets;

pub async fn index() -> Response {
    serve_file("index.html")
}

pub async fn fallback_asset(uri: Uri) -> Response {
    let trimmed = uri.path().trim_start_matches('/');
    if !trimmed.is_empty() && UiAssets::get(trimmed).is_some() {
        serve_file(trimmed)
    } else if trimmed.starts_with("api/") || trimmed.starts_with("torznab/") {
        (StatusCode::NOT_FOUND, "Not found").into_response()
    } else {
        serve_file("index.html")
    }
}

fn serve_file(path: &str) -> Response {
    match UiAssets::get(path) {
        Some(content) => {
            let mime = mime_guess::from_path(path).first_or_octet_stream();
            let mut headers = HeaderMap::new();
            if let Ok(val) = HeaderValue::from_str(mime.as_ref()) {
                headers.insert(CONTENT_TYPE, val);
            }
            (StatusCode::OK, headers, content.data.into_owned()).into_response()
        }
        None => (StatusCode::NOT_FOUND, "Not found").into_response(),
    }
}
