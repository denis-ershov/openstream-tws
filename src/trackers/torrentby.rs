use reqwest::Client;
use scraper::{Html, Selector};

use crate::encoding::{decode_html, encode_query_component, TrackerEncoding};
use crate::models::{SearchRequest, TrackerConfig, TrackerRelease};
use crate::trackers::{
    auth_headers, extract_info_hash, infer_video_categories, parse_size_bytes, parse_u32,
    resolve_url, BoxFuture, TrackerAdapter, TrackerAuthContext,
};

pub struct TorrentByAdapter;

impl TrackerAdapter for TorrentByAdapter {
    fn slug(&self) -> &'static str {
        "torrentby"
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
            let url = if !req.query.trim().is_empty() {
                format!(
                    "{base}/search/?search={}&category=0",
                    encode_query_component(req.query.trim(), TrackerEncoding::Utf8)
                )
            } else {
                format!("{base}/today/")
            };

            let resp = client.get(&url).headers(auth_headers(auth)).send().await?;
            if !resp.status().is_success() {
                anyhow::bail!("torrent.by HTTP {}", resp.status());
            }
            let bytes = resp.bytes().await?;
            let html_text = decode_html(&bytes, TrackerEncoding::Utf8);
            if is_torrentby_captcha(&html_text) {
                anyhow::bail!(
                    "torrent.by запросил капчу (/ban_free/) для текущего IP — откройте https://torrent.by в браузере или укажите прокси/cookie в настройках трекера"
                );
            }
            Ok(parse_torrentby_html(&html_text, base, cfg))
        })
    }
}

pub fn is_torrentby_captcha(html_text: &str) -> bool {
    html_text.contains("/ban_free/") || html_text.contains("captcha_no_bd.png")
}

pub fn parse_torrentby_html(
    html_text: &str,
    base_url: &str,
    cfg: &TrackerConfig,
) -> Vec<TrackerRelease> {
    let doc = Html::parse_document(html_text);
    let row_sel = Selector::parse("tr[class^=\"ttable_col\"]").unwrap();
    let title_sel = Selector::parse("td:nth-child(3) a").unwrap();
    let dl_sel = Selector::parse("a.dwnld").unwrap();
    let magnet_sel = Selector::parse("a[href^=\"magnet:?xt=\"]").unwrap();
    let size_sel = Selector::parse("td:nth-child(5)").unwrap();
    let seed_sel = Selector::parse("font[color=\"green\"]").unwrap();
    let leech_sel = Selector::parse("font[color=\"red\"]").unwrap();

    let mut out = Vec::new();
    for row in doc.select(&row_sel) {
        let Some(title_el) = row.select(&title_sel).next() else {
            continue;
        };
        let title = title_el.text().collect::<String>().trim().to_string();
        if title.is_empty() {
            continue;
        }
        let details_href = title_el.value().attr("href").unwrap_or_default();
        let guid = resolve_url(base_url, details_href);

        let magnet = row
            .select(&magnet_sel)
            .next()
            .and_then(|e| e.value().attr("href"))
            .map(ToOwned::to_owned);
        let info_hash = magnet.as_deref().and_then(extract_info_hash);
        let download_target = row
            .select(&dl_sel)
            .next()
            .and_then(|e| e.value().attr("href"))
            .map(|h| resolve_url(base_url, h))
            .or_else(|| magnet.clone());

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
        let categories = infer_video_categories(&title);

        out.push(TrackerRelease {
            title,
            guid: guid.clone(),
            info_url: Some(guid),
            download_target,
            magnet_url: magnet,
            info_hash,
            indexer: cfg.name.clone(),
            indexer_id: cfg.id,
            size,
            seeders,
            leechers,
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
    fn parses_torrentby_sample_row() {
        let html = r#"
        <table>
          <tr class="ttable_col1">
            <td>Сегодня</td>
            <td><a class="dwnld" href="/download/555123.torrent">DL</a><a href="magnet:?xt=urn:btih:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa&dn=hp">M</a></td>
            <td><a href="/555123/">Гарри Поттер / Harry Potter [01x01-02 из 08] (2026) WEB-DL 1080p</a></td>
            <td>0</td>
            <td>9.10 GB</td>
            <td><font color="green">87</font> / <font color="red">5</font></td>
          </tr>
        </table>"#;
        let cfg = default_trackers(12)
            .into_iter()
            .find(|t| t.slug == "torrentby")
            .unwrap();
        let items = parse_torrentby_html(html, "https://torrent.by", &cfg);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].indexer, "torrent.by");
        assert_eq!(items[0].seeders, Some(87));
        assert_eq!(items[0].leechers, Some(5));
        assert_eq!(
            items[0].info_hash.as_deref(),
            Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
        );
        assert_eq!(items[0].categories, vec![5000]);
    }

    #[test]
    fn detects_torrentby_captcha_page() {
        let html = r#"<form method="POST" action="https://torrent.by/ban_free/"><img src="https://torrent.by/captcha_no_bd.png" /></form>"#;
        assert!(is_torrentby_captcha(html));
        assert!(!is_torrentby_captcha("<table><tr class=\"ttable_col1\"></tr></table>"));
    }
}
