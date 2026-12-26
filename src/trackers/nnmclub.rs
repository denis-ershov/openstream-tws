use chrono::{DateTime, Utc};
use reqwest::header::CONTENT_TYPE;
use reqwest::Client;
use scraper::{Html, Selector};

use crate::encoding::{decode_html, encode_form_body, TrackerEncoding};
use crate::models::{SearchRequest, TrackerConfig, TrackerRelease};
use crate::trackers::{
    auth_headers, infer_video_categories, parse_size_bytes, parse_u32, resolve_url, BoxFuture,
    TrackerAdapter, TrackerAuthContext,
};

pub struct NnmClubAdapter;

impl TrackerAdapter for NnmClubAdapter {
    fn slug(&self) -> &'static str {
        "nnmclub"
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
            let url = format!("{base}/forum/tracker.php");
            let has_cookie = auth.cookie.as_deref().map(str::trim).is_some_and(|c| !c.is_empty());
            let sds = if has_cookie { "-1" } else { "4" };

            let body = encode_form_body(
                &[
                    ("f[]", "-1"),
                    ("o", "1"),
                    ("s", "2"),
                    ("tm", "-1"),
                    ("shf", "1"),
                    ("sha", "1"),
                    ("ta", "-1"),
                    ("sns", "-1"),
                    ("sds", sds),
                    ("nm", req.query.trim()),
                    ("submit", "Поиск"),
                ],
                TrackerEncoding::Windows1251,
            );

            let mut headers = auth_headers(auth);
            headers.insert(
                CONTENT_TYPE,
                "application/x-www-form-urlencoded".parse().unwrap(),
            );

            let resp = client.post(&url).headers(headers).body(body).send().await?;
            if !resp.status().is_success() {
                anyhow::bail!("NoNaMe Club HTTP {}", resp.status());
            }
            let bytes = resp.bytes().await?;
            let html_text = decode_html(&bytes, TrackerEncoding::Windows1251);
            Ok(parse_nnmclub_html(&html_text, base, cfg))
        })
    }
}

pub fn parse_nnmclub_html(html_text: &str, base_url: &str, cfg: &TrackerConfig) -> Vec<TrackerRelease> {
    let doc = Html::parse_document(html_text);
    let row_sel = Selector::parse("table.forumline.tablesorter > tbody > tr, table.forumline > tbody > tr").unwrap();
    let topic_sel = Selector::parse("a[href^=\"viewtopic.php?t=\"]").unwrap();
    let dl_sel = Selector::parse("a[href^=\"download.php?id=\"]").unwrap();
    let size_sel = Selector::parse("td:nth-child(6) > u, td:nth-child(6)").unwrap();
    let seed_sel = Selector::parse("td.seedmed > b, td.seedmed").unwrap();
    let leech_sel = Selector::parse("td.leechmed > b, td.leechmed").unwrap();
    let date_sel = Selector::parse("td:last-child > u").unwrap();

    let mut out = Vec::new();
    for row in doc.select(&row_sel) {
        let Some(topic_el) = row.select(&topic_sel).next() else {
            continue;
        };
        let Some(dl_el) = row.select(&dl_sel).next() else {
            continue;
        };
        let title = topic_el.text().collect::<String>().trim().to_string();
        if title.is_empty() {
            continue;
        }
        let topic_href = topic_el.value().attr("href").unwrap_or_default();
        let dl_href = dl_el.value().attr("href").unwrap_or_default();
        let guid = resolve_url(&format!("{base_url}/forum"), topic_href);
        let download_target = Some(resolve_url(&format!("{base_url}/forum"), dl_href));

        let size = row
            .select(&size_sel)
            .next()
            .and_then(|e| parse_size_bytes(&e.text().collect::<String>()));
        let seeders = row
            .select(&seed_sel)
            .next()
            .and_then(|e| parse_u32(&e.text().collect::<String>()));
        let leechers = row
            .select(&leech_sel)
            .next()
            .and_then(|e| parse_u32(&e.text().collect::<String>()));
        let publish_date = row
            .select(&date_sel)
            .next()
            .and_then(|e| e.text().collect::<String>().trim().parse::<i64>().ok())
            .and_then(|ts| DateTime::<Utc>::from_timestamp(ts, 0));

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
            leechers,
            publish_date,
            categories,
            imdb_id: None,
        });
    }
    out
}
