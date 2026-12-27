use reqwest::Client;
use reqwest::header::CONTENT_TYPE;
use scraper::{Html, Selector};

use crate::encoding::{TrackerEncoding, encode_form_body, encode_query_component};
use crate::models::{SearchRequest, TrackerConfig, TrackerRelease};
use crate::trackers::{
    BoxFuture, TrackerAdapter, TrackerAuthContext, infer_video_categories, parse_size_bytes,
    parse_u32, resolve_url, transport_get_html,
};
use crate::transport::{AccessState, TransportError};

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
            let (Some(user), Some(pass)) = (auth.username.as_deref(), auth.password.as_deref())
            else {
                return Err(TransportError::new(
                    AccessState::AuthenticationRequired,
                    "RiperAM requires username/password or cookie",
                )
                .into());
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
                .await
                .map_err(|e| TransportError::from_reqwest(&e))?;
            let (cookie, _) =
                super::checked_login_response(resp, self.slug(), TrackerEncoding::Utf8).await?;
            Ok(cookie)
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
            let html_text =
                transport_get_html(client, &url, cfg, auth, TrackerEncoding::Utf8).await?;
            Ok(parse_riperam_html(&html_text, base, cfg))
        })
    }

    fn fetch_latest_page<'a>(
        &'a self,
        client: &'a Client,
        base_url: &'a str,
        cfg: &'a TrackerConfig,
        auth: &'a TrackerAuthContext,
        page: usize,
        limit: usize,
    ) -> BoxFuture<'a, anyhow::Result<Vec<TrackerRelease>>> {
        Box::pin(async move {
            let base = base_url.trim_end_matches('/');
            let start = page.saturating_mul(50);
            let url = format!(
                "{base}/search.php?tracker_search=torrent&keywords=&terms=all&fp=0&sc=1&sf=titleonly&sr=topics&sk=t&sd=d&st=0&ch=300&t=0&start={start}"
            );
            let html_text =
                transport_get_html(client, &url, cfg, auth, TrackerEncoding::Utf8).await?;
            let mut items = parse_riperam_html(&html_text, base, cfg);
            if limit > 0 && items.len() > limit {
                items.truncate(limit);
            }
            Ok(items)
        })
    }
}

pub fn parse_riperam_html(
    html_text: &str,
    base_url: &str,
    cfg: &TrackerConfig,
) -> Vec<TrackerRelease> {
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
        let download_target = dl_el.value().attr("href").map(|h| resolve_url(base_url, h));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::default_trackers;

    #[test]
    fn parses_riperam_sample_row() {
        let html = r#"
        <ul>
          <li class="row">
            <dt>
              <a class="topictitle" href="./viewtopic.php?t=40123">Оппенгеймер / Oppenheimer (2023) BDRip 1080p DUB</a>
              <a href="./download/file.php?id=99012">DL</a>
              <span>12.4 GB</span>
            </dt>
            <span class="seed">73</span>
          </li>
        </ul>"#;
        let cfg = default_trackers(12)
            .into_iter()
            .find(|t| t.slug == "riperam")
            .unwrap();
        let items = parse_riperam_html(html, "https://riperam.org", &cfg);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].guid, "https://riperam.org/viewtopic.php?t=40123");
        assert_eq!(
            items[0].download_target.as_deref(),
            Some("https://riperam.org/download/file.php?id=99012")
        );
        assert_eq!(items[0].seeders, Some(73));
        assert!(items[0].size.unwrap() > 12_000_000_000);
    }
}
