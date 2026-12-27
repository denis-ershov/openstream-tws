use reqwest::Client;
use scraper::{Html, Selector};

use crate::encoding::{TrackerEncoding, encode_query_component};
use crate::models::{SearchRequest, TrackerConfig, TrackerRelease};
use crate::trackers::{
    BoxFuture, TrackerAdapter, TrackerAuthContext, infer_video_categories, parse_size_bytes,
    parse_u32, resolve_url, transport_get_html,
};

pub struct BigFanGroupAdapter;

impl TrackerAdapter for BigFanGroupAdapter {
    fn slug(&self) -> &'static str {
        "bigfangroup"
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
            let q = encode_query_component(req.query.trim(), TrackerEncoding::Windows1251);
            let url =
                format!("{base}/browse.php?ajax=1&search={q}&cat=0&incldead=1&year=0&format=0");
            let html_text =
                transport_get_html(client, &url, cfg, auth, TrackerEncoding::Windows1251).await?;
            Ok(parse_bigfangroup_html(&html_text, base, cfg))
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
            let url = format!(
                "{base}/browse.php?ajax=1&search=&cat=0&incldead=1&year=0&format=0&page={page}"
            );
            let html_text =
                transport_get_html(client, &url, cfg, auth, TrackerEncoding::Windows1251).await?;
            let mut items = parse_bigfangroup_html(&html_text, base, cfg);
            if limit > 0 && items.len() > limit {
                items.truncate(limit);
            }
            Ok(items)
        })
    }
}

pub fn parse_bigfangroup_html(
    html_text: &str,
    base_url: &str,
    cfg: &TrackerConfig,
) -> Vec<TrackerRelease> {
    let doc = Html::parse_document(html_text);
    let row_sel = Selector::parse("tbody#highlighted > tr, table tr").unwrap();
    let details_sel = Selector::parse("a[href^=\"details.php?id=\"]").unwrap();
    let size_sel = Selector::parse("td:nth-child(6)").unwrap();
    let seed_sel = Selector::parse("td:nth-child(7)").unwrap();
    let leech_sel = Selector::parse("td:nth-child(8)").unwrap();

    let mut out = Vec::new();
    for row in doc.select(&row_sel) {
        let Some(details_el) = row.select(&details_sel).next() else {
            continue;
        };
        let title = details_el.text().collect::<String>().trim().to_string();
        if title.is_empty() {
            continue;
        }
        let href = details_el.value().attr("href").unwrap_or_default();
        let guid = resolve_url(base_url, href);
        let download_target = Some(resolve_url(
            base_url,
            &href.replace("details.php", "download.php"),
        ));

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
            magnet_url: None,
            info_hash: None,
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
    fn parses_bigfangroup_sample_row() {
        let html = r#"
        <table>
          <tbody id="highlighted">
            <tr>
              <td>cat</td>
              <td><a href="details.php?id=88421">Человек-бензопила / Chainsaw Man S01E01-12 (2022) BDRip 1080p AniLibria</a></td>
              <td>c3</td>
              <td>c4</td>
              <td>c5</td>
              <td>14.5 GB</td>
              <td>64</td>
              <td>3</td>
            </tr>
          </tbody>
        </table>"#;
        let cfg = default_trackers(12)
            .into_iter()
            .find(|t| t.slug == "bigfangroup")
            .unwrap();
        let items = parse_bigfangroup_html(html, "https://bigfangroup.org", &cfg);
        assert_eq!(items.len(), 1);
        assert_eq!(
            items[0].guid,
            "https://bigfangroup.org/details.php?id=88421"
        );
        assert_eq!(
            items[0].download_target.as_deref(),
            Some("https://bigfangroup.org/download.php?id=88421")
        );
        assert_eq!(items[0].seeders, Some(64));
        assert_eq!(items[0].leechers, Some(3));
        assert_eq!(items[0].categories, vec![5000]);
    }
}
