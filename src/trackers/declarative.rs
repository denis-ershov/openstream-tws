use std::collections::HashMap;
use std::path::Path;

use reqwest::header::CONTENT_TYPE;
use reqwest::Client;
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};

use crate::encoding::{encode_form_body, encode_query_component, TrackerEncoding};
use crate::models::{SearchRequest, TrackerCapabilities, TrackerConfig, TrackerRelease};
use crate::security::validate_mirror_url;
use crate::trackers::{
    auth_headers, extract_info_hash, fetch_html_checked, infer_video_categories, parse_size_bytes,
    parse_u32, resolve_url, BoxFuture, TrackerAdapter, TrackerAuthContext,
};
use crate::transport::TransportError;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeclarativeSelectors {
    pub row: String,
    pub title: String,
    #[serde(default)]
    pub link: Option<String>,
    #[serde(default)]
    pub download: Option<String>,
    #[serde(default)]
    pub magnet: Option<String>,
    #[serde(default)]
    pub size: Option<String>,
    #[serde(default)]
    pub seeders: Option<String>,
    #[serde(default)]
    pub leechers: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeclarativeTrackerSpec {
    pub id: u32,
    pub slug: String,
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub requires_auth: bool,
    pub mirrors: Vec<String>,
    #[serde(default = "default_encoding")]
    pub encoding: String,
    #[serde(default = "default_method")]
    pub method: String,
    /// Шаблон пути поиска относительно зеркала: например `/search?q={query}`
    pub search_path: String,
    #[serde(default)]
    pub form_fields: HashMap<String, String>,
    #[serde(default)]
    pub allow_insecure_tls: bool,
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
    #[serde(default = "default_rpm")]
    pub rate_limit_per_min: u32,
    #[serde(default)]
    pub supports_imdb: bool,
    #[serde(default = "default_true")]
    pub supports_movies: bool,
    #[serde(default = "default_true")]
    pub supports_tv: bool,
    #[serde(default = "default_true")]
    pub supports_anime: bool,
    pub selectors: DeclarativeSelectors,
}

fn default_true() -> bool {
    true
}
fn default_encoding() -> String {
    "utf-8".to_string()
}
fn default_method() -> String {
    "GET".to_string()
}
fn default_timeout() -> u64 {
    12
}
fn default_rpm() -> u32 {
    20
}

impl DeclarativeTrackerSpec {
    pub fn tracker_encoding(&self) -> TrackerEncoding {
        if self.encoding.eq_ignore_ascii_case("windows-1251")
            || self.encoding.eq_ignore_ascii_case("cp1251")
        {
            TrackerEncoding::Windows1251
        } else {
            TrackerEncoding::Utf8
        }
    }

    pub fn capabilities(&self) -> TrackerCapabilities {
        TrackerCapabilities {
            supports_imdb: self.supports_imdb,
            supports_movies: self.supports_movies,
            supports_tv: self.supports_tv,
            supports_anime: self.supports_anime,
            encoding: if matches!(self.tracker_encoding(), TrackerEncoding::Windows1251) {
                "windows-1251".to_string()
            } else {
                "utf-8".to_string()
            },
            declarative: true,
        }
    }

    pub fn to_tracker_config(&self) -> anyhow::Result<TrackerConfig> {
        let mut clean_mirrors = Vec::new();
        for m in &self.mirrors {
            clean_mirrors.push(validate_mirror_url(m)?);
        }
        if clean_mirrors.is_empty() {
            anyhow::bail!("Declarative tracker '{}' has no valid mirrors", self.slug);
        }
        Ok(TrackerConfig {
            id: self.id,
            slug: self.slug.clone(),
            name: self.name.clone(),
            enabled: self.enabled,
            requires_auth: self.requires_auth,
            mirrors: clean_mirrors,
            proxy_url: None,
            allow_insecure_tls: self.allow_insecure_tls,
            timeout_secs: self.timeout_secs.clamp(3, 60),
            rate_limit_per_min: self.rate_limit_per_min.clamp(5, 300),
            username: None,
            password_enc: None,
            cookie_enc: None,
            session_cookie_enc: None,
            session_updated_at: None,
        })
    }
}

/// Загружает все декларативные YAML-адаптеры из `<data_dir>/trackers/*.yaml|*.yml`.
pub fn load_declarative_specs(data_dir: &Path) -> HashMap<String, DeclarativeTrackerSpec> {
    let mut map = HashMap::new();
    let dir = data_dir.join("trackers");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return map;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase());
        if !matches!(ext.as_deref(), Some("yaml" | "yml")) {
            continue;
        }
        match std::fs::read_to_string(&path)
            .map_err(anyhow::Error::from)
            .and_then(|raw| serde_yml::from_str::<DeclarativeTrackerSpec>(&raw).map_err(anyhow::Error::from))
        {
            Ok(spec) => {
                if let Err(err) = spec.to_tracker_config() {
                    tracing::warn!(path = %path.display(), error = %err, "Skipped invalid declarative tracker YAML");
                    continue;
                }
                tracing::info!(slug = %spec.slug, id = spec.id, "Loaded declarative YAML tracker adapter");
                map.insert(spec.slug.to_ascii_lowercase(), spec);
            }
            Err(err) => {
                tracing::warn!(path = %path.display(), error = %err, "Failed to parse declarative tracker YAML");
            }
        }
    }
    map
}

pub struct DeclarativeAdapter {
    spec: DeclarativeTrackerSpec,
}

impl DeclarativeAdapter {
    pub fn new(spec: DeclarativeTrackerSpec) -> Self {
        Self { spec }
    }
}

impl TrackerAdapter for DeclarativeAdapter {
    fn slug(&self) -> &'static str {
        "declarative"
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
            let enc = self.spec.tracker_encoding();
            let q_enc = encode_query_component(req.query.trim(), enc);
            let imdb_enc = encode_query_component(req.imdb_id.as_deref().unwrap_or(""), enc);

            let path = self
                .spec
                .search_path
                .replace("{query}", &q_enc)
                .replace("{imdb}", &imdb_enc);
            let url = resolve_url(base, &path);

            let resp = if self.spec.method.eq_ignore_ascii_case("POST") {
                let mut pairs: Vec<(String, String)> = Vec::with_capacity(self.spec.form_fields.len());
                for (k, v) in &self.spec.form_fields {
                    let rendered = v
                        .replace("{query}", req.query.trim())
                        .replace("{imdb}", req.imdb_id.as_deref().unwrap_or(""));
                    pairs.push((k.clone(), rendered));
                }
                let refs: Vec<(&str, &str)> =
                    pairs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
                let body = encode_form_body(&refs, enc);
                let mut headers = auth_headers(auth);
                headers.insert(
                    CONTENT_TYPE,
                    "application/x-www-form-urlencoded".parse().unwrap(),
                );
                client
                    .post(&url)
                    .headers(headers)
                    .body(body)
                    .send()
                    .await
                    .map_err(|e| TransportError::from_reqwest(&e))?
            } else {
                client
                    .get(&url)
                    .headers(auth_headers(auth))
                    .send()
                    .await
                    .map_err(|e| TransportError::from_reqwest(&e))?
            };

            let html_text = fetch_html_checked(resp, cfg, enc).await?;
            Ok(parse_declarative_html(&html_text, base, cfg, &self.spec.selectors))
        })
    }
}

pub fn parse_declarative_html(
    html_text: &str,
    base_url: &str,
    cfg: &TrackerConfig,
    selectors: &DeclarativeSelectors,
) -> Vec<TrackerRelease> {
    let doc = Html::parse_document(html_text);
    let Ok(row_sel) = Selector::parse(&selectors.row) else {
        return Vec::new();
    };
    let Ok(title_sel) = Selector::parse(&selectors.title) else {
        return Vec::new();
    };
    let link_sel = selectors.link.as_deref().and_then(|s| Selector::parse(s).ok());
    let dl_sel = selectors.download.as_deref().and_then(|s| Selector::parse(s).ok());
    let magnet_sel = selectors.magnet.as_deref().and_then(|s| Selector::parse(s).ok());
    let size_sel = selectors.size.as_deref().and_then(|s| Selector::parse(s).ok());
    let seed_sel = selectors.seeders.as_deref().and_then(|s| Selector::parse(s).ok());
    let leech_sel = selectors.leechers.as_deref().and_then(|s| Selector::parse(s).ok());

    let mut out = Vec::new();
    for row in doc.select(&row_sel) {
        let Some(title_el) = row.select(&title_sel).next() else {
            continue;
        };
        let title = title_el.text().collect::<String>().trim().to_string();
        if title.is_empty() {
            continue;
        }
        let href = link_sel
            .as_ref()
            .and_then(|s| row.select(s).next())
            .and_then(|e| e.value().attr("href"))
            .or_else(|| title_el.value().attr("href"))
            .unwrap_or_default();
        if href.is_empty() {
            continue;
        }
        let guid = resolve_url(base_url, href);

        let magnet = magnet_sel
            .as_ref()
            .and_then(|s| row.select(s).next())
            .and_then(|e| e.value().attr("href"))
            .map(ToOwned::to_owned);
        let info_hash = magnet.as_deref().and_then(extract_info_hash);

        let download_target = dl_sel
            .as_ref()
            .and_then(|s| row.select(s).next())
            .and_then(|e| e.value().attr("href"))
            .map(|h| resolve_url(base_url, h))
            .or_else(|| magnet.clone());

        let size = size_sel
            .as_ref()
            .and_then(|s| row.select(s).next())
            .and_then(|e| parse_size_bytes(&e.text().collect::<String>()));
        let seeders = seed_sel
            .as_ref()
            .and_then(|s| row.select(s).next())
            .and_then(|e| parse_u32(&e.text().collect::<String>()));
        let leechers = leech_sel
            .as_ref()
            .and_then(|s| row.select(s).next())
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

    #[test]
    fn parses_yaml_spec_and_extracts_releases() {
        let yaml = r#"
id: 101
slug: custom_demo
name: Custom Demo Tracker
mirrors:
  - https://example.org
encoding: utf-8
method: GET
search_path: "/search?q={query}"
selectors:
  row: "table.list tr.item"
  title: "a.name"
  magnet: "a.mag"
  size: "td.sz"
  seeders: "td.sd"
  leechers: "td.lc"
"#;
        let spec: DeclarativeTrackerSpec = serde_yml::from_str(yaml).unwrap();
        let cfg = spec.to_tracker_config().unwrap();
        let html = r#"
        <table class="list">
          <tr class="item">
            <td><a class="name" href="/t/42">Matrix (1999) BDRemux 2160p DV</a></td>
            <td><a class="mag" href="magnet:?xt=urn:btih:1111111111111111111111111111111111111111">M</a></td>
            <td class="sz">62.5 GB</td>
            <td class="sd">310</td>
            <td class="lc">9</td>
          </tr>
        </table>"#;
        let items = parse_declarative_html(html, "https://example.org", &cfg, &spec.selectors);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].guid, "https://example.org/t/42");
        assert_eq!(items[0].seeders, Some(310));
        assert_eq!(
            items[0].info_hash.as_deref(),
            Some("1111111111111111111111111111111111111111")
        );
    }
}
