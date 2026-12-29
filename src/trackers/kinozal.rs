use reqwest::Client;
use reqwest::header::CONTENT_TYPE;
use scraper::{Html, Selector};

use crate::encoding::{TrackerEncoding, decode_html, encode_form_body, encode_query_component};
use crate::models::{DownloadArtifact, SearchRequest, TrackerConfig, TrackerRelease};
use crate::trackers::{
    BoxFuture, TrackerAdapter, TrackerAuthContext, auth_headers, clearance_cookie_pair,
    default_download, extract_info_hash, extract_set_cookies, infer_video_categories,
    no_redirect_client, parse_size_bytes, parse_u32, resolve_url, transport_get_html,
};
use crate::transport::{
    AccessState, MAX_HTML_BYTES, TransportError, classify_html_body, classify_http_response,
    read_body_limited,
};

fn checked_login(
    status: reqwest::StatusCode,
    headers: &reqwest::header::HeaderMap,
    html: &str,
) -> Result<String, TransportError> {
    // Успешный вход: 302 на userdetails.php с сессионными uid+pass в
    // Set-Cookie. Редирект не выполняем (см. login), иначе cookie теряются.
    if status.is_redirection() {
        let cookie = extract_set_cookies(headers);
        let has_session = cookie.as_deref().is_some_and(|c| {
            ["uid", "pass"].iter().all(|want| {
                c.split(';')
                    .filter_map(|p| p.trim().split_once('='))
                    .any(|(n, v)| n == *want && !v.trim().is_empty())
            })
        });
        return if has_session {
            Ok(cookie.unwrap())
        } else {
            Err(TransportError::new(
                AccessState::AuthenticationRequired,
                "Kinozal не вернул сессию",
            )
            .with_status(status.as_u16()))
        };
    }
    if !status.is_success() {
        return Err(classify_http_response("Kinozal (M)", status, headers, html));
    }
    if let Some(err) = classify_html_body("kinozal", "Kinozal (M)", html, true) {
        return Err(err);
    }
    let lower = html.to_lowercase();
    let cookie = extract_set_cookies(headers);
    if lower.contains("неверный логин")
        || lower.contains("div class=\"red\"")
        || !lower.contains("logout.php")
    {
        return Err(TransportError::new(
            AccessState::AuthenticationRequired,
            "Kinozal не подтвердил вход",
        )
        .with_status(status.as_u16()));
    }
    cookie
        .filter(|c| {
            c.split(';').any(|pair| {
                pair.split_once('=')
                    .is_some_and(|(_, v)| !v.trim().is_empty())
            })
        })
        .ok_or_else(|| {
            TransportError::new(
                AccessState::AuthenticationRequired,
                "Kinozal не вернул сессию",
            )
        })
}

fn checked_results(
    html: &str,
    base: &str,
    cfg: &TrackerConfig,
) -> anyhow::Result<Vec<TrackerRelease>> {
    let items = parse_kinozal_html(html, base, cfg);
    if items.is_empty()
        && ![
            "ничего не найдено",
            "нет раздач",
            "нет активных раздач",
            "найдено 0 раздач",
            "уточните параметры поиска",
            "поиск не дал результатов",
            "не найдено",
        ]
        .iter()
        .any(|marker| html.to_lowercase().contains(marker))
    {
        return Err(TransportError::new(
            AccessState::ParseError,
            "Kinozal вернул неизвестную разметку",
        )
        .with_status(200)
        .into());
    }
    Ok(items)
}

pub struct KinozalAdapter;

impl TrackerAdapter for KinozalAdapter {
    fn slug(&self) -> &'static str {
        "kinozal"
    }

    fn login<'a>(
        &'a self,
        _client: &'a Client,
        base_url: &'a str,
        auth: &'a TrackerAuthContext,
    ) -> BoxFuture<'a, anyhow::Result<Option<String>>> {
        Box::pin(async move {
            let (Some(user), Some(pass)) = (auth.username.as_deref(), auth.password.as_deref())
            else {
                return Err(TransportError::new(
                    AccessState::AuthenticationRequired,
                    "Kinozal requires username and password (or manual cookie)",
                )
                .into());
            };
            let base = base_url.trim_end_matches('/');
            let body = encode_form_body(
                &[("username", user), ("password", pass)],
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
            let resp = no_redirect_client()
                .post(format!("{base}/takelogin.php"))
                .headers(headers)
                .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(body)
                .send()
                .await
                .map_err(|e| TransportError::from_reqwest(&e))?;
            let status = resp.status();
            let headers = resp.headers().clone();
            let bytes = read_body_limited(resp, MAX_HTML_BYTES).await?;
            let html = decode_html(&bytes, TrackerEncoding::Windows1251);
            checked_login(status, &headers, &html)
                .map(Some)
                .map_err(Into::into)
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
            let html_text =
                transport_get_html(client, &url, cfg, auth, TrackerEncoding::Windows1251).await?;
            checked_results(&html_text, base, cfg)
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
            let url = format!("{base}/browse.php?s=&g=0&c=0&v=0&d=0&w=0&t=0&f=0&page={page}");
            let html_text =
                transport_get_html(client, &url, cfg, auth, TrackerEncoding::Windows1251).await?;
            let mut items = checked_results(&html_text, base, cfg)?;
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
            // Kinozal (M) умеет отдавать infoHash через get_srv_details.php?action=2&id=<id>
            if let Ok(parsed) = url::Url::parse(&resolve_url(base_url, target))
                && let Some((_, id)) = parsed.query_pairs().find(|(k, _)| k == "id")
            {
                let base = base_url.trim_end_matches('/');
                let details_url = format!("{base}/get_srv_details.php?action=2&id={id}");
                if let Ok(resp) = client
                    .get(&details_url)
                    .headers(auth_headers(auth))
                    .send()
                    .await
                    && resp.status().is_success()
                    && let Ok(bytes) = read_body_limited(resp, MAX_HTML_BYTES).await
                {
                    let html = decode_html(&bytes, TrackerEncoding::Windows1251);
                    if let Some(hash) = extract_info_hash(&html) {
                        return Ok(DownloadArtifact::Magnet(format!(
                            "magnet:?xt=urn:btih:{hash}"
                        )));
                    }
                }
            }
            default_download(client, base_url, auth, target).await
        })
    }
}

pub fn parse_kinozal_html(
    html_text: &str,
    base_url: &str,
    cfg: &TrackerConfig,
) -> Vec<TrackerRelease> {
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
    fn login_requires_positive_evidence() {
        use reqwest::StatusCode;
        let mut headers = reqwest::header::HeaderMap::new();
        assert!(checked_login(StatusCode::OK, &headers, "logout.php").is_err());
        headers.insert("set-cookie", "session=fixture".parse().unwrap());
        for (code, state) in [
            (401, AccessState::SessionExpired),
            (403, AccessState::AccessDenied),
            (429, AccessState::RateLimited),
        ] {
            let err = checked_login(StatusCode::from_u16(code).unwrap(), &headers, "logout.php")
                .unwrap_err();
            assert_eq!(err.state, state);
        }
        headers.insert("cf-mitigated", "challenge".parse().unwrap());
        assert_eq!(
            checked_login(StatusCode::FORBIDDEN, &headers, "")
                .unwrap_err()
                .state,
            AccessState::ChallengeRequired
        );
        headers.remove("cf-mitigated");
        assert!(checked_login(StatusCode::OK, &headers, "login").is_err());
        assert!(checked_login(StatusCode::OK, &headers, "logout.php").is_ok());
    }

    #[test]
    fn empty_results_are_distinct_from_unknown_markup() {
        let cfg = default_trackers(12).remove(3);
        assert!(checked_results("<html>error</html>", "https://example.org", &cfg).is_err());
        for empty_html in [
            "Ничего не найдено",
            "Найдено 0 раздач. Нет активных раздач, приносим извинения. Пожалуйста, уточните параметры поиска",
        ] {
            assert!(
                checked_results(empty_html, "https://example.org", &cfg)
                    .unwrap()
                    .is_empty()
            );
        }
    }

    #[test]
    fn parses_kinozal_sample_row() {
        let html = r#"
        <table>
          <tbody>
            <tr>
              <td>cat</td>
              <td class="nam"><a href="/details.php?id=2049123">Фоллаут (2 сезон: 1-8 серии из 8) / Fallout / 2025 / ДБ / WEB-DL (1080p)</a></td>
              <td>comm</td>
              <td>16.8 ГБ</td>
              <td>512</td>
              <td>27</td>
            </tr>
          </tbody>
        </table>"#;
        let cfg = default_trackers(12)
            .into_iter()
            .find(|t| t.slug == "kinozal")
            .unwrap();
        let items = parse_kinozal_html(html, "https://kinozal.me", &cfg);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].guid, "https://kinozal.me/details.php?id=2049123");
        assert_eq!(
            items[0].download_target.as_deref(),
            Some("https://kinozal.me/download.php?id=2049123")
        );
        assert_eq!(items[0].seeders, Some(512));
        assert_eq!(items[0].leechers, Some(27));
        assert_eq!(items[0].categories, vec![5000]);
    }
}
