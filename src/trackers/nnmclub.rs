use chrono::{DateTime, Utc};
use reqwest::Client;
use scraper::{Html, Selector};

use crate::encoding::TrackerEncoding;
use crate::models::{SearchRequest, TrackerConfig, TrackerRelease};
use crate::trackers::{
    BoxFuture, TrackerAdapter, TrackerAuthContext, infer_video_categories, parse_size_bytes,
    parse_u32, resolve_url, transport_post_form_html,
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
            let has_cookie = auth
                .cookie
                .as_deref()
                .map(str::trim)
                .is_some_and(|c| !c.is_empty());
            let sds = if has_cookie { "-1" } else { "4" };

            let html_text = transport_post_form_html(
                client,
                &url,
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
                cfg,
                auth,
                TrackerEncoding::Windows1251,
            )
            .await?;
            Ok(parse_nnmclub_html(&html_text, base, cfg))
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
            let url = if page == 0 {
                format!("{base}/forum/tracker.php")
            } else {
                format!("{base}/forum/tracker.php?start={start}")
            };
            let has_cookie = auth
                .cookie
                .as_deref()
                .map(str::trim)
                .is_some_and(|c| !c.is_empty());
            let sds = if has_cookie { "-1" } else { "4" };
            let html_text = transport_post_form_html(
                client,
                &url,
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
                    ("nm", ""),
                    ("submit", "Поиск"),
                ],
                cfg,
                auth,
                TrackerEncoding::Windows1251,
            )
            .await?;
            let mut items = parse_nnmclub_html(&html_text, base, cfg);
            if limit > 0 && items.len() > limit {
                items.truncate(limit);
            }
            Ok(items)
        })
    }
}

pub fn parse_nnmclub_html(
    html_text: &str,
    base_url: &str,
    cfg: &TrackerConfig,
) -> Vec<TrackerRelease> {
    let doc = Html::parse_document(html_text);
    let row_sel =
        Selector::parse("table.forumline.tablesorter > tbody > tr, table.forumline > tbody > tr")
            .unwrap();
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::default_trackers;

    #[test]
    fn parses_nnmclub_sample_row() {
        let html = r#"
        <table class="forumline tablesorter">
          <tbody>
            <tr>
              <td>cat</td>
              <td>icon</td>
              <td><a href="viewtopic.php?t=1700001">Дюна: Часть вторая / Dune: Part Two (2024) BDRemux 2160p DV HDR10+</a></td>
              <td>author</td>
              <td><a href="download.php?id=999111">DL</a></td>
              <td><u>53687091200</u> 50.00 GB</td>
              <td class="seedmed"><b>342</b></td>
              <td class="leechmed"><b>19</b></td>
              <td><u>1766700000</u> 26 Дек 2025</td>
            </tr>
          </tbody>
        </table>"#;
        let cfg = default_trackers(12)
            .into_iter()
            .find(|t| t.slug == "nnmclub")
            .unwrap();
        let items = parse_nnmclub_html(html, "https://nnmclub.to", &cfg);
        assert_eq!(items.len(), 1);
        assert_eq!(
            items[0].guid,
            "https://nnmclub.to/forum/viewtopic.php?t=1700001"
        );
        assert_eq!(
            items[0].download_target.as_deref(),
            Some("https://nnmclub.to/forum/download.php?id=999111")
        );
        assert_eq!(items[0].size, Some(53687091200));
        assert_eq!(items[0].seeders, Some(342));
        assert_eq!(items[0].leechers, Some(19));
        assert!(items[0].publish_date.is_some());
    }
}
