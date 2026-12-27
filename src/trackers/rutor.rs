use reqwest::Client;
use scraper::{Html, Selector};

use crate::encoding::{TrackerEncoding, encode_query_component};
use crate::models::{SearchRequest, TrackerConfig, TrackerRelease};
use crate::trackers::{
    BoxFuture, TrackerAdapter, TrackerAuthContext, extract_info_hash, infer_video_categories,
    parse_size_bytes, parse_u32, resolve_url, transport_get_html,
};

pub struct RuTorAdapter;

impl TrackerAdapter for RuTorAdapter {
    fn slug(&self) -> &'static str {
        "rutor"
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
            let url = if let Some(imdb) = req.imdb_id.as_deref().filter(|s| !s.trim().is_empty()) {
                format!(
                    "{base}/search/0/0/010/0/{}",
                    encode_query_component(imdb, TrackerEncoding::Utf8)
                )
            } else if !req.query.trim().is_empty() {
                format!(
                    "{base}/search/0/0/100/0/{}",
                    encode_query_component(req.query.trim(), TrackerEncoding::Utf8)
                )
            } else {
                format!("{base}/")
            };

            let html_text =
                transport_get_html(client, &url, cfg, auth, TrackerEncoding::Utf8).await?;
            Ok(parse_rutor_html(&html_text, base, cfg))
        })
    }

    fn fetch_latest<'a>(
        &'a self,
        client: &'a Client,
        base_url: &'a str,
        cfg: &'a TrackerConfig,
        auth: &'a TrackerAuthContext,
        limit: usize,
    ) -> BoxFuture<'a, anyhow::Result<Vec<TrackerRelease>>> {
        self.fetch_latest_page(client, base_url, cfg, auth, 0, limit)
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
            let url = if page == 0 {
                format!("{base}/")
            } else {
                format!("{base}/browse/{page}/0/0/0")
            };
            let html_text =
                transport_get_html(client, &url, cfg, auth, TrackerEncoding::Utf8).await?;
            let mut items = parse_rutor_html(&html_text, base, cfg);
            if limit > 0 && items.len() > limit {
                items.truncate(limit);
            }
            Ok(items)
        })
    }
}

pub fn parse_rutor_html(
    html_text: &str,
    base_url: &str,
    cfg: &TrackerConfig,
) -> Vec<TrackerRelease> {
    let doc = Html::parse_document(html_text);
    let row_sel = Selector::parse("tr").unwrap();
    let magnet_sel = Selector::parse("a[href^=\"magnet:?xt=\"]").unwrap();
    let title_sel = Selector::parse("td:nth-of-type(2) a[href^=\"/torrent/\"]").unwrap();
    let dl_sel = Selector::parse("a[href*=\"/download/\"]").unwrap();
    let td_sel = Selector::parse("td").unwrap();
    let seed_sel = Selector::parse("span.green").unwrap();
    let leech_sel = Selector::parse("span.red").unwrap();

    let mut out = Vec::new();
    for row in doc.select(&row_sel) {
        let Some(magnet_el) = row.select(&magnet_sel).next() else {
            continue;
        };
        let Some(title_el) = row.select(&title_sel).next() else {
            continue;
        };
        let title: String = title_el.text().collect::<String>().trim().to_string();
        if title.is_empty() {
            continue;
        }
        let details_href = title_el.value().attr("href").unwrap_or_default();
        let guid = resolve_url(base_url, details_href);
        let magnet = magnet_el.value().attr("href").map(ToOwned::to_owned);
        let info_hash = magnet.as_deref().and_then(extract_info_hash);
        let download_target = row
            .select(&dl_sel)
            .next()
            .and_then(|el| el.value().attr("href"))
            .map(|h| resolve_url(base_url, h))
            .or_else(|| magnet.clone());

        let mut size = None;
        for td in row.select(&td_sel) {
            let txt = td.text().collect::<String>();
            if (txt.contains("GB")
                || txt.contains("MB")
                || txt.contains("TB")
                || txt.contains("KB"))
                && let Some(parsed) = parse_size_bytes(&txt)
            {
                size = Some(parsed);
                break;
            }
        }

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
    fn parses_rutor_sample_row() {
        let html = r#"
        <table>
          <tr class="gai">
            <td>25 Дек 26</td>
            <td>
              <a class="downgif" href="/download/1001234"><img src="d.gif"/></a>
              <a href="magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=hp">M</a>
              <a href="/torrent/1001234/garri-potter">Гарри Поттер / Harry Potter [S01E01-02 of 08] (2026) WEB-DL 1080p | Movie Dubbing RUS</a>
            </td>
            <td align="right">9.1&nbsp;GB</td>
            <td align="center"><span class="green">124</span> / <span class="red">12</span></td>
          </tr>
        </table>"#;
        let cfg = default_trackers(12)
            .into_iter()
            .find(|t| t.slug == "rutor")
            .unwrap();
        let items = parse_rutor_html(html, "https://rutor.info", &cfg);
        assert_eq!(items.len(), 1);
        assert_eq!(
            items[0].info_hash.as_deref(),
            Some("0123456789abcdef0123456789abcdef01234567")
        );
        assert_eq!(items[0].seeders, Some(124));
        assert_eq!(items[0].categories, vec![5000]);
    }
}
