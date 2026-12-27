use axum::extract::{Path, Query, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;

use crate::api::AppState;
use crate::models::SearchRequest;

#[derive(Debug, Deserialize)]
pub struct TorznabParams {
    pub t: Option<String>,
    pub q: Option<String>,
    pub imdbid: Option<String>,
    pub cat: Option<String>,
    pub limit: Option<usize>,
    pub apikey: Option<String>,
}

pub async fn torznab_all(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<TorznabParams>,
) -> Response {
    handle_torznab(state, headers, None, params).await
}

pub async fn torznab_single(
    State(state): State<AppState>,
    Path(indexer_id): Path<u32>,
    headers: HeaderMap,
    Query(params): Query<TorznabParams>,
) -> Response {
    handle_torznab(state, headers, Some(indexer_id), params).await
}

async fn handle_torznab(
    state: AppState,
    headers: HeaderMap,
    indexer_id: Option<u32>,
    params: TorznabParams,
) -> Response {
    let action = params.t.as_deref().unwrap_or("caps").to_ascii_lowercase();
    if action == "caps" {
        return xml_response(StatusCode::OK, build_caps_xml());
    }

    if !state
        .verify_api_auth_scoped(&headers, params.apikey.as_deref(), Some("search"))
        .await
    {
        return xml_response(
            StatusCode::UNAUTHORIZED,
            r#"<?xml version="1.0" encoding="UTF-8"?><error code="100" description="Incorrect user credentials"/>"#.to_string(),
        );
    }

    let query = params.q.unwrap_or_default().trim().to_string();
    let imdb_id = params.imdbid.map(|id| {
        if id.starts_with("tt") {
            id
        } else {
            format!("tt{id}")
        }
    });
    let categories: Vec<u32> = params
        .cat
        .unwrap_or_default()
        .split(',')
        .filter_map(|s| s.trim().parse::<u32>().ok())
        .collect();
    let limit = params.limit.unwrap_or(100).clamp(1, 500);

    let outcome = state
        .engine
        .search(SearchRequest {
            query,
            imdb_id,
            categories,
            indexer_ids: indexer_id.map(|id| vec![id]),
            include_disabled: false,
            ignore_cooldown: false,
            limit,
            bypass_cache: false,
        })
        .await;

    let mut xml = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:atom="http://www.w3.org/2005/Atom" xmlns:torznab="http://torznab.com/schemas/2015/feed">
<channel>
<title>OpenStream TWS</title>
<description>OpenStream TWS Torznab Feed</description>
"#,
    );

    for rel in outcome.releases {
        let dl_target = rel.download_target.as_deref().unwrap_or(&rel.guid);
        let (link, grant) = state
            .compatibility_link(
                &headers,
                params.apikey.as_deref(),
                rel.indexer_id,
                dl_target,
            )
            .await;
        let pub_date = rel.publish_date.map(|d| d.to_rfc2822()).unwrap_or_default();
        let size = rel.size.unwrap_or(0);
        let seeders = rel.seeders.unwrap_or(0);
        let peers = seeders.saturating_add(rel.leechers.unwrap_or(0));

        xml.push_str("<item>\n");
        xml.push_str(&format!("<title>{}</title>\n", escape_xml(&rel.title)));
        xml.push_str(&format!(
            "<guid isPermaLink=\"true\">{}</guid>\n",
            escape_xml(&rel.guid)
        ));
        xml.push_str(&format!("<link>{}</link>\n", escape_xml(&link)));
        if let Some(ref info_url) = rel.info_url {
            xml.push_str(&format!("<comments>{}</comments>\n", escape_xml(info_url)));
        }
        if !pub_date.is_empty() {
            xml.push_str(&format!("<pubDate>{}</pubDate>\n", escape_xml(&pub_date)));
        }
        xml.push_str(&format!("<size>{size}</size>\n"));
        xml.push_str(&format!(
            "<enclosure url=\"{}\" length=\"{size}\" type=\"application/x-bittorrent\"/>\n",
            escape_xml(&link)
        ));
        if let Some(grant) = grant {
            xml.push_str(&format!(
                r#"<torznab:attr name="twsdownloadgrant" value="{}"/>"#,
                escape_xml(&grant)
            ));
        }
        for cat in &rel.categories {
            xml.push_str(&format!(
                "<torznab:attr name=\"category\" value=\"{cat}\"/>\n"
            ));
        }
        xml.push_str(&format!(
            "<torznab:attr name=\"seeders\" value=\"{seeders}\"/>\n"
        ));
        xml.push_str(&format!(
            "<torznab:attr name=\"peers\" value=\"{peers}\"/>\n"
        ));
        if let Some(ref hash) = rel.info_hash {
            xml.push_str(&format!(
                "<torznab:attr name=\"infohash\" value=\"{}\"/>\n",
                escape_xml(hash)
            ));
        }
        if let Some(ref magnet) = rel.magnet_url {
            xml.push_str(&format!(
                "<torznab:attr name=\"magneturl\" value=\"{}\"/>\n",
                escape_xml(magnet)
            ));
        }
        xml.push_str("</item>\n");
    }

    xml.push_str("</channel>\n</rss>");
    xml_response(StatusCode::OK, xml)
}

fn build_caps_xml() -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<caps>
  <server title="OpenStream TWS" version="{}"/>
  <limits default="100" max="500"/>
  <searching>
    <search available="yes" supportedParams="q"/>
    <tv-search available="yes" supportedParams="q,season,ep,imdbid"/>
    <movie-search available="yes" supportedParams="q,imdbid"/>
  </searching>
  <categories>
    <category id="2000" name="Movies"/>
    <category id="5000" name="TV"/>
    <category id="8000" name="Other"/>
  </categories>
</caps>"#,
        env!("CARGO_PKG_VERSION")
    )
}

fn xml_response(status: StatusCode, body: String) -> Response {
    let mut headers = HeaderMap::new();
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("application/rss+xml; charset=utf-8"),
    );
    (status, headers, body).into_response()
}

fn escape_xml(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
