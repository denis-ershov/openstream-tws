use reqwest::header::CONTENT_TYPE;
use reqwest::Client;
use scraper::{Html, Selector};

use crate::encoding::{decode_html, encode_form_body, encode_query_component, TrackerEncoding};
use crate::models::{SearchRequest, TrackerConfig, TrackerRelease};
use crate::trackers::{
    auth_headers, extract_set_cookies, infer_video_categories, parse_size_bytes, parse_u32,
    resolve_url, BoxFuture, TrackerAdapter, TrackerAuthContext,
};

pub struct RiperAmAdapter;

impl TrackerAdapter for RiperAmAdapter {
    fn slug(&self) -> &'static str {
        "riperam"
    }

    fn login<'a>(
        &'a self,
        client: &'a Client,
        base_url: &'a str,
        auth: &'a TrackerAuthContext,
    ) -> BoxFuture<'a, anyhow::Result<Option<String>>> {
        Box::pin(async move {
            let (Some(user), Some(pass)) = (auth.username.as_deref(), auth.password.as_deref()) else {
                anyhow::bail!("RiperAM requires username/password or cookie");
            };
            let base = base_url.trim_end_matches('/');
            let body = encode_form_body(
                &[
                    ("username", user),
                    ("password", pass),
                    ("autologin", "on"),
                    ("login", "Вход"),
                ],
                TrackerEncoding::Utf8,
            );
            let resp = client
                .post(format!("{base}/ucp.php?mode=login"))
                .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(body)
                .send()
                .await?;
            Ok(extract_set_cookies(resp.headers()))
        })
    }

    fn search<'a>(
        &'a self,
        client: &'a Client,
        base_url: &'a str,
        cfg: &'a TrackerConfig,
        auth: &'a TrackerAuthContext,
        req: &'a SearchRequest,
    ) -> BoxFuture<'a, anyhow::Result<Vec<TrackerRelease>>> {
        Box::pin(async move {
            let base = base_url.trim_end_matches('/');
            let q = encode_query_component(req.query.trim(), TrackerEncoding::Utf8);
            let url = format!(
                "{base}/search.php?tracker_search=torrent&keywords={q}&terms=all&fp=0&sc=1&sf=titleonly&sr=topics&sk=t&sd=d&st=0&ch=300&t=0"
            );
            let resp = client.get(&url).headers(auth_headers(auth)).send().await?;
            if !resp.status().is_success() {
                anyhow::bail!("RiperAM HTTP {}", resp.status());
            }
            let bytes = resp.bytes().await?;
            let html_text = decode_html(&bytes, TrackerEncoding::Utf8);
            Ok(parse_riperam_html(&html_text, base, cfg))
        })
    }
}

pub fn parse_riperam_html(html_text: &str, base_url: &str, cfg: &TrackerConfig) -> Vec<TrackerRelease> {
    let doc = Html::parse_document(html_text);
    let row_sel = Selector::parse("li.row").unwrap();
    let title_sel = Selector::parse("a.topictitle").unwrap();
    let dl_sel = Selector::parse("a[href*=\"download/file.php?id=\"]").unwrap();
    let dt_sel = Selector::parse("dt").unwrap();
    let seed_sel = Selector::parse("span.seed, td.seedmed").unwrap();

    let mut out = Vec::new();
    for row in doc.select(&row_sel) {
        let Some(dl_el) = row.select(&dl_sel).next() else {
            continue;
        };
        let Some(title_el) = row.select(&title_sel).next() else {
            continue;
        };
        let title = title_el.text().collect::<String>().trim().to_string();
        if title.is_empty() {
            continue;
        }
        let guid = resolve_url(base_url, title_el.value().attr("href").unwrap_or_default());
        let download_target = dl_el
            .value()
            .attr("href")
            .map(|h| resolve_url(base_url, h));
        let size = row
            .select(&dt_sel)
            .next()
            .and_then(|e| parse_size_bytes(&e.text().collect::<String>()));
        let seeders = row
            .select(&seed_sel)
            .next()
            .and_then(|e| parse_u32(&e.text().collect::<String>()));
        let categories = infer_video_categories(&title);

        out.push(TrackerRelease {
            title,
            guid: guid.clone(),
            info_url: Some(guid),
            download_target,
            magnet_url: None,
            info_hash: None,
            indexer: cfg.name.clone(),
            indexer_id: cfg.id,
            size,
            seeders,
            leechers: None,
            publish_date: None,
            categories,
            imdb_id: None,
        });
    }
    out
}
