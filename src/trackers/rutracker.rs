use reqwest::header::CONTENT_TYPE;
use reqwest::Client;
use scraper::{Html, Selector};

use crate::encoding::{decode_html, encode_form_body, TrackerEncoding};
use crate::models::{SearchRequest, TrackerConfig, TrackerRelease};
use crate::trackers::{
    auth_headers, extract_set_cookies, infer_video_categories, parse_size_bytes, parse_u32,
    resolve_url, BoxFuture, TrackerAdapter, TrackerAuthContext,
};

pub struct RuTrackerAdapter;

impl TrackerAdapter for RuTrackerAdapter {
    fn slug(&self) -> &'static str {
        "rutracker"
    }

    fn login<'a>(
        &'a self,
        client: &'a Client,
        base_url: &'a str,
        auth: &'a TrackerAuthContext,
    ) -> BoxFuture<'a, anyhow::Result<Option<String>>> {
        Box::pin(async move {
            let (Some(user), Some(pass)) = (auth.username.as_deref(), auth.password.as_deref()) else {
                anyhow::bail!("RuTracker requires username/password or bb_session cookie");
            };
            let base = base_url.trim_end_matches('/');
            let body = encode_form_body(
                &[
                    ("login_username", user),
                    ("login_password", pass),
                    ("login", "Вход"),
                ],
                TrackerEncoding::Windows1251,
            );
            let resp = client
                .post(format!("{base}/forum/login.php"))
                .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(body)
                .send()
                .await?;
            let cookie = extract_set_cookies(resp.headers());
            let bytes = resp.bytes().await?;
            let html = decode_html(&bytes, TrackerEncoding::Windows1251);
            if html.contains("cap_sid") && cookie.as_deref().map(|c| !c.contains("bb_session")).unwrap_or(true) {
                anyhow::bail!("RuTracker requested CAPTCHA — paste bb_session cookie in tracker settings");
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
            let url = format!("{base}/forum/tracker.php");
            let body = encode_form_body(
                &[("nm", req.query.trim()), ("o", "10"), ("s", "2")],
                TrackerEncoding::Windows1251,
            );
            let mut headers = auth_headers(auth);
            headers.insert(
                CONTENT_TYPE,
                "application/x-www-form-urlencoded".parse().unwrap(),
            );
            let resp = client.post(&url).headers(headers).body(body).send().await?;
            if !resp.status().is_success() {
                anyhow::bail!("RuTracker HTTP {}", resp.status());
            }
            let bytes = resp.bytes().await?;
            let html_text = decode_html(&bytes, TrackerEncoding::Windows1251);
            if html_text.contains("login_username") && !html_text.contains("tor-tbl") {
                anyhow::bail!("RuTracker session expired (login required)");
            }
            Ok(parse_rutracker_html(&html_text, base, cfg))
        })
    }
}

pub fn parse_rutracker_html(html_text: &str, base_url: &str, cfg: &TrackerConfig) -> Vec<TrackerRelease> {
    let doc = Html::parse_document(html_text);
    let row_sel = Selector::parse("table#tor-tbl > tbody > tr").unwrap();
    let topic_sel = Selector::parse("a.tLink, a[href*=\"viewtopic.php?t=\"]").unwrap();
    let dl_sel = Selector::parse("a.tr-dl, a[href*=\"dl.php?t=\"]").unwrap();
    let seed_sel = Selector::parse("b.seedmed, td.seedmed").unwrap();
    let leech_sel = Selector::parse("td.leechmed").unwrap();

    let mut out = Vec::new();
    for row in doc.select(&row_sel) {
        let Some(topic_el) = row.select(&topic_sel).next() else {
            continue;
        };
        let title = topic_el.text().collect::<String>().trim().to_string();
        if title.is_empty() {
            continue;
        }
        let href = topic_el.value().attr("href").unwrap_or_default();
        let guid = resolve_url(&format!("{base_url}/forum"), href);
        let dl_el = row.select(&dl_sel).next();
        let download_target = dl_el
            .and_then(|e| e.value().attr("href"))
            .map(|h| resolve_url(&format!("{base_url}/forum"), h));
        let size = dl_el.and_then(|e| parse_size_bytes(&e.text().collect::<String>()));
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
