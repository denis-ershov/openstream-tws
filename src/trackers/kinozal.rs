use reqwest::header::CONTENT_TYPE;
use reqwest::Client;
use scraper::{Html, Selector};

use crate::encoding::{decode_html, encode_form_body, encode_query_component, TrackerEncoding};
use crate::models::{DownloadArtifact, SearchRequest, TrackerConfig, TrackerRelease};
use crate::trackers::{
    auth_headers, default_download, extract_info_hash, extract_set_cookies, infer_video_categories,
    parse_size_bytes, parse_u32, resolve_url, BoxFuture, TrackerAdapter, TrackerAuthContext,
};

pub struct KinozalAdapter;

impl TrackerAdapter for KinozalAdapter {
    fn slug(&self) -> &'static str {
        "kinozal"
    }

    fn login<'a>(
        &'a self,
        client: &'a Client,
        base_url: &'a str,
        auth: &'a TrackerAuthContext,
    ) -> BoxFuture<'a, anyhow::Result<Option<String>>> {
        Box::pin(async move {
            let (Some(user), Some(pass)) = (auth.username.as_deref(), auth.password.as_deref()) else {
                anyhow::bail!("Kinozal requires username and password (or manual cookie)");
            };
            let base = base_url.trim_end_matches('/');
            let body = encode_form_body(
                &[("username", user), ("password", pass)],
                TrackerEncoding::Windows1251,
            );
            let resp = client
                .post(format!("{base}/takelogin.php"))
                .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(body)
                .send()
                .await?;
            let cookie = extract_set_cookies(resp.headers());
            let bytes = resp.bytes().await?;
            let html = decode_html(&bytes, TrackerEncoding::Windows1251);
            if html.contains("Неверный логин") || html.contains("div class=\"red\"") {
                anyhow::bail!("Kinozal login rejected");
            }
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
            let q = encode_query_component(req.query.trim(), TrackerEncoding::Windows1251);
            let url = format!("{base}/browse.php?s={q}&g=0&c=0&v=0&d=0&w=0&t=0&f=0");
            let resp = client.get(&url).headers(auth_headers(auth)).send().await?;
            if !resp.status().is_success() {
                anyhow::bail!("Kinozal HTTP {}", resp.status());
            }
            let bytes = resp.bytes().await?;
            let html_text = decode_html(&bytes, TrackerEncoding::Windows1251);
            Ok(parse_kinozal_html(&html_text, base, cfg))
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
            // Kinozal (M) умеет отдавать infoHash через get_srv_details.php?action=2&id=<id>
            if let Ok(parsed) = url::Url::parse(&resolve_url(base_url, target)) {
                if let Some((_, id)) = parsed.query_pairs().find(|(k, _)| k == "id") {
                    let base = base_url.trim_end_matches('/');
                    let details_url = format!("{base}/get_srv_details.php?action=2&id={id}");
                    if let Ok(resp) = client.get(&details_url).headers(auth_headers(auth)).send().await {
                        if resp.status().is_success() {
                            if let Ok(bytes) = resp.bytes().await {
                                let html = decode_html(&bytes, TrackerEncoding::Windows1251);
                                if let Some(hash) = extract_info_hash(&html) {
                                    return Ok(DownloadArtifact::Magnet(format!(
                                        "magnet:?xt=urn:btih:{hash}"
                                    )));
                                }
                            }
                        }
                    }
                }
            }
            default_download(client, base_url, auth, target).await
        })
    }
}

pub fn parse_kinozal_html(html_text: &str, base_url: &str, cfg: &TrackerConfig) -> Vec<TrackerRelease> {
    let doc = Html::parse_document(html_text);
    let row_sel = Selector::parse("table > tbody > tr").unwrap();
    let link_sel = Selector::parse("td.nam a[href^=\"/details.php?\"]").unwrap();
    let size_sel = Selector::parse("td:nth-child(4)").unwrap();
    let seed_sel = Selector::parse("td:nth-child(5)").unwrap();
    let leech_sel = Selector::parse("td:nth-child(6)").unwrap();

    let mut out = Vec::new();
    for row in doc.select(&row_sel) {
        let Some(link_el) = row.select(&link_sel).next() else {
            continue;
        };
        let title = link_el.text().collect::<String>().trim().to_string();
        if title.is_empty() {
            continue;
        }
        let href = link_el.value().attr("href").unwrap_or_default();
        let guid = resolve_url(base_url, href);
        let download_target = Some(resolve_url(base_url, &href.replace("details.php", "download.php")));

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
