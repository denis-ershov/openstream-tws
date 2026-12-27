use reqwest::Client;
use reqwest::header::CONTENT_TYPE;
use scraper::{Html, Selector};

use crate::encoding::{TrackerEncoding, decode_html, encode_form_body};
use crate::models::{DownloadArtifact, SearchRequest, TrackerConfig, TrackerRelease};
use crate::trackers::{
    BoxFuture, TrackerAdapter, TrackerAuthContext, auth_headers, default_download,
    extract_magnet_from_text, infer_video_categories, parse_size_bytes, parse_u32, resolve_url,
    transport_get_html, transport_post_form_html,
};
use crate::transport::{
    AccessState, MAX_TORRENT_BYTES, TransportError, classify_http_response, read_body_limited,
    validate_bencode_torrent,
};

pub struct SelezenAdapter;

impl TrackerAdapter for SelezenAdapter {
    fn slug(&self) -> &'static str {
        "selezen"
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
                    "seleZen requires username/password or cookie",
                )
                .into());
            };
            let base = base_url.trim_end_matches('/');
            let body = encode_form_body(
                &[
                    ("login_name", user),
                    ("login_password", pass),
                    ("login", "submit"),
                ],
                TrackerEncoding::Utf8,
            );
            let resp = client
                .post(format!("{base}/index.php"))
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
            let story = req
                .imdb_id
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(req.query.trim());
            let titleonly = if req.imdb_id.is_some() { "0" } else { "3" };
            let html_text = transport_post_form_html(
                client,
                &format!("{base}/index.php"),
                &[
                    ("do", "search"),
                    ("subaction", "search"),
                    ("showposts", "1"),
                    ("titleonly", titleonly),
                    ("story", story),
                    ("sortby", "date"),
                    ("resorder", "desc"),
                ],
                cfg,
                auth,
                TrackerEncoding::Utf8,
            )
            .await?;
            Ok(parse_selezen_html(&html_text, base, cfg))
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
                format!("{base}/page/{}/", page + 1)
            };
            let html_text =
                transport_get_html(client, &url, cfg, auth, TrackerEncoding::Utf8).await?;
            let mut items = parse_selezen_html(&html_text, base, cfg);
            if limit > 0 && items.len() > limit {
                items.truncate(limit);
            }
            Ok(items)
        })
    }

    fn download<'a>(
        &'a self,
        client: &'a Client,
        base_url: &'a str,
        auth: &'a TrackerAuthContext,
        target: &'a str,
    ) -> BoxFuture<'a, anyhow::Result<DownloadArtifact>> {
        Box::pin(async move {
            // seleZen хранит magnet/ссылку на .torrent внутри страницы релиза
            let url = resolve_url(base_url, target);
            let resp = client
                .get(&url)
                .headers(auth_headers(auth))
                .send()
                .await
                .map_err(|e| TransportError::from_reqwest(&e))?;
            if !resp.status().is_success() {
                let status = resp.status();
                let headers = resp.headers().clone();
                return Err(classify_http_response("seleZen detail", status, &headers, "").into());
            }
            let bytes = read_body_limited(resp, MAX_TORRENT_BYTES).await?;
            if validate_bencode_torrent(&bytes) {
                return Ok(DownloadArtifact::TorrentBytes {
                    bytes,
                    filename: "release.torrent".to_string(),
                });
            }
            let html = decode_html(&bytes, TrackerEncoding::Utf8);
            if let Some(magnet) = extract_magnet_from_text(&html) {
                return Ok(DownloadArtifact::Magnet(magnet));
            }
            let found_href = {
                let doc = Html::parse_document(&html);
                let dl_sel = Selector::parse("a[href*=\"do=download\"]").unwrap();
                doc.select(&dl_sel)
                    .next()
                    .and_then(|e| e.value().attr("href"))
                    .map(ToOwned::to_owned)
            };
            if let Some(href) = found_href {
                return default_download(client, base_url, auth, &href).await;
            }
            Err(TransportError::new(
                AccessState::SessionExpired,
                "seleZen download link not found (check session/auth)",
            )
            .into())
        })
    }
}

pub fn parse_selezen_html(
    html_text: &str,
    base_url: &str,
    cfg: &TrackerConfig,
) -> Vec<TrackerRelease> {
    let doc = Html::parse_document(html_text);
    let card_sel = Selector::parse("div.card").unwrap();
    let h4_sel = Selector::parse("h4").unwrap();
    let link_sel = Selector::parse("a").unwrap();
    let size_sel = Selector::parse("a span.bx-download").unwrap();
    let seed_sel = Selector::parse("i.bx-chevrons-up").unwrap();

    let mut out = Vec::new();
    for card in doc.select(&card_sel) {
        let Some(h4) = card.select(&h4_sel).next() else {
            continue;
        };
        let title = h4.text().collect::<String>().trim().to_string();
        if title.is_empty() {
            continue;
        }
        let href = card
            .select(&link_sel)
            .find(|a| a.select(&h4_sel).next().is_some())
            .and_then(|a| a.value().attr("href"))
            .unwrap_or_default();
        if href.is_empty() || href.contains("/news/") {
            continue;
        }
        let guid = resolve_url(base_url, href);

        let size = card
            .select(&size_sel)
            .next()
            .and_then(|span| span.parent())
            .and_then(scraper::ElementRef::wrap)
            .and_then(|a| parse_size_bytes(&a.text().collect::<String>()));

        let seeders = card
            .select(&seed_sel)
            .next()
            .and_then(|icon| icon.parent())
            .and_then(scraper::ElementRef::wrap)
            .and_then(|a| {
                let txt = a.text().collect::<String>();
                txt.split_whitespace().next().and_then(parse_u32)
            });

        let categories = infer_video_categories(&title);

        out.push(TrackerRelease {
            title,
            guid: guid.clone(),
            info_url: Some(guid.clone()),
            download_target: Some(guid),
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
    fn parses_selezen_sample_card() {
        let html = r##"
        <div class="card">
          <a href="/releases/12345-interstellar.html"><h4>Интерстеллар / Interstellar (2014) BDRemux 2160p HDR</h4></a>
          <a href="#"><span class="bx-download"></span> 68.4 GB</a>
          <a href="#"><i class="bx-chevrons-up"></i> 145</a>
        </div>"##;
        let cfg = default_trackers(12)
            .into_iter()
            .find(|t| t.slug == "selezen")
            .unwrap();
        let items = parse_selezen_html(html, "https://use.selezen.club", &cfg);
        assert_eq!(items.len(), 1);
        assert_eq!(
            items[0].guid,
            "https://use.selezen.club/releases/12345-interstellar.html"
        );
        assert_eq!(items[0].seeders, Some(145));
        assert!(items[0].size.unwrap() > 68_000_000_000);
        assert_eq!(items[0].categories, vec![2000]);
    }
}
