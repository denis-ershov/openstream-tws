use reqwest::Client;
use reqwest::header::CONTENT_TYPE;
use scraper::{Html, Selector};

use crate::encoding::{TrackerEncoding, encode_form_body, encode_query_component};
use crate::models::{SearchRequest, TrackerConfig, TrackerRelease};
use crate::trackers::{
    BoxFuture, TrackerAdapter, TrackerAuthContext, auth_headers, clearance_cookie_pair,
    infer_video_categories, parse_size_bytes, parse_u32, resolve_url, transport_get_html,
};
use crate::transport::{AccessState, TransportError};

pub struct RuTrackerAdapter;

fn has_session(cookie: Option<&str>) -> bool {
    cookie
        .unwrap_or_default()
        .split(';')
        .filter_map(|pair| pair.trim().split_once('='))
        .rfind(|(name, _)| *name == "bb_session")
        .is_some_and(|(_, v)| !matches!(v.trim(), "" | "0" | "deleted" | "\"\""))
}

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
            let (Some(user), Some(pass)) = (auth.username.as_deref(), auth.password.as_deref())
            else {
                return Err(TransportError::new(
                    AccessState::AuthenticationRequired,
                    "RuTracker requires username/password or bb_session cookie",
                )
                .into());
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
            // Вход по паролю не должен подтверждаться старой сессией, но
            // `cf_clearance` от шлюза (seed перед логином) — нужен для CF.
            let mut headers = auth_headers(auth);
            headers.remove(reqwest::header::COOKIE);
            if let Some(pair) = clearance_cookie_pair(auth.cookie.as_deref())
                && let Ok(val) = reqwest::header::HeaderValue::from_str(&pair)
            {
                headers.insert(reqwest::header::COOKIE, val);
            }
            let resp = client
                .post(format!("{base}/forum/login.php"))
                .redirect(reqwest::redirect::Policy::none())
                .headers(headers)
                .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(body)
                .send()
                .await
                .map_err(|e| TransportError::from_reqwest(&e))?;
            let (cookie, html) =
                super::checked_login_response(resp, self.slug(), TrackerEncoding::Windows1251)
                    .await?;
            if !has_session(cookie.as_deref()) {
                let (state, message) = if html.contains("cap_sid") {
                    (
                        AccessState::CaptchaRequired,
                        "RuTracker запрашивает ручную проверку",
                    )
                } else {
                    (
                        AccessState::AuthenticationRequired,
                        "RuTracker не подтвердил сессию",
                    )
                };
                return Err(TransportError::new(state, message).into());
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
            // Поиск GET-параметрами: тот же HTML для парсера, но работает
            // через GET-only шлюзы (Byparr) с импортированной сессией.
            let q = encode_query_component(req.query.trim(), TrackerEncoding::Windows1251);
            let url = format!("{base}/forum/tracker.php?nm={q}&o=10&s=2");
            let html_text =
                transport_get_html(client, &url, cfg, auth, TrackerEncoding::Windows1251).await?;
            Ok(parse_rutracker_html(&html_text, base, cfg))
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
            let start = page.saturating_mul(50).to_string();
            // o=1 — сортировка по дате регистрации (свежие раздачи первыми), s=2 — DESC.
            // GET-параметры вместо POST — совместимость с GET-only шлюзами.
            let url = if page == 0 {
                format!("{base}/forum/tracker.php?nm=&o=1&s=2")
            } else {
                format!("{base}/forum/tracker.php?nm=&o=1&s=2&start={start}")
            };
            let html_text =
                transport_get_html(client, &url, cfg, auth, TrackerEncoding::Windows1251).await?;
            let mut items = parse_rutracker_html(&html_text, base, cfg);
            if limit > 0 && items.len() > limit {
                items.truncate(limit);
            }
            Ok(items)
        })
    }
}

pub fn parse_rutracker_html(
    html_text: &str,
    base_url: &str,
    cfg: &TrackerConfig,
) -> Vec<TrackerRelease> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::default_trackers;

    #[test]
    fn login_requires_named_nonempty_session() {
        assert!(!has_session(None));
        for value in [
            "sid=bb_session",
            "other_bb_session=abc",
            "bb_session=",
            "bb_session=deleted",
            "bb_session=ok; bb_session=0",
        ] {
            assert!(!has_session(Some(value)));
        }
        assert!(has_session(Some("lang=ru; bb_session=fixture==")));
    }

    #[test]
    fn parses_rutracker_sample_row() {
        let html = r#"
        <table id="tor-tbl">
          <tbody>
            <tr>
              <td><a class="tLink" href="viewtopic.php?t=6543210">Провожающая в последний путь Фрирен / Sousou no Frieren [TV] [1-28 из 28] [RUS(int), JAP+Sub] [2023, BDRip 1080p]</a></td>
              <td><a class="tr-dl" href="dl.php?t=6543210">24.6 GB ↓</a></td>
              <td><b class="seedmed">890</b></td>
              <td class="leechmed">41</td>
            </tr>
          </tbody>
        </table>"#;
        let cfg = default_trackers(12)
            .into_iter()
            .find(|t| t.slug == "rutracker")
            .unwrap();
        let items = parse_rutracker_html(html, "https://rutracker.org", &cfg);
        assert_eq!(items.len(), 1);
        assert_eq!(
            items[0].guid,
            "https://rutracker.org/forum/viewtopic.php?t=6543210"
        );
        assert_eq!(
            items[0].download_target.as_deref(),
            Some("https://rutracker.org/forum/dl.php?t=6543210")
        );
        assert_eq!(items[0].seeders, Some(890));
        assert_eq!(items[0].leechers, Some(41));
        assert!(items[0].size.unwrap() > 24_000_000_000);
    }
}
