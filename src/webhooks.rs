use std::sync::Arc;
use std::time::Duration;

use hmac::{Hmac, Mac};
use reqwest::Client;
use sha2::Sha256;
use tokio::sync::mpsc;

use crate::history::ReleaseEvent;
use crate::models::WebhookRecord;
use crate::security::validate_mirror_url;
use crate::storage::StateStore;
use crate::transport::client::SafeDnsResolver;

type HmacSha256 = Hmac<Sha256>;

const WEBHOOK_QUEUE_CAPACITY: usize = 128;

/// Выделенный асинхронный диспетчер Webhooks (HMAC-SHA256 подпись + SSRF-защита + retry).
pub struct WebhookDispatcher {
    tx: mpsc::Sender<Vec<ReleaseEvent>>,
    store: Arc<StateStore>,
    client: Client,
}

impl WebhookDispatcher {
    pub fn spawn(store: Arc<StateStore>) -> Arc<Self> {
        let client = Client::builder()
            .timeout(Duration::from_secs(8))
            .connect_timeout(Duration::from_secs(4))
            .dns_resolver(Arc::new(SafeDnsResolver))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("OpenStream-TWS/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("webhook http client");

        let (tx, mut rx) = mpsc::channel::<Vec<ReleaseEvent>>(WEBHOOK_QUEUE_CAPACITY);
        let dispatcher = Arc::new(Self {
            tx,
            store: Arc::clone(&store),
            client: client.clone(),
        });

        let bg_store = Arc::clone(&store);
        let bg_client = client;
        tokio::spawn(async move {
            while let Some(events) = rx.recv().await {
                if events.is_empty() {
                    continue;
                }
                let hooks = bg_store.webhooks().await;
                for hook in hooks.into_iter().filter(|h| h.enabled) {
                    let matched: Vec<&ReleaseEvent> = events
                        .iter()
                        .filter(|ev| webhook_matches_event(&hook, ev))
                        .collect();
                    if matched.is_empty() {
                        continue;
                    }
                    let secret = bg_store.decrypt_opt(&hook.secret_enc);
                    let payload = serde_json::json!({
                        "app": "OpenStream TWS",
                        "version": env!("CARGO_PKG_VERSION"),
                        "webhookId": hook.id,
                        "count": matched.len(),
                        "events": matched,
                    });
                    let result = deliver_with_retry(&bg_client, &hook.url, secret.as_deref(), &payload).await;
                    let status_str = match result {
                        Ok(code) => format!("ok:{code}"),
                        Err(err) => format!("err:{err}"),
                    };
                    let _ = bg_store.record_webhook_delivery(&hook.id, &status_str).await;
                }
            }
        });

        dispatcher
    }

    pub fn notify(&self, events: Vec<ReleaseEvent>) {
        if events.is_empty() {
            return;
        }
        let _ = self.tx.try_send(events);
    }

    pub async fn send_test(&self, hook_id: &str) -> anyhow::Result<u16> {
        let hook = self
            .store
            .get_webhook_by_id(hook_id)
            .await
            .ok_or_else(|| anyhow::anyhow!("Webhook not found"))?;
        validate_mirror_url(&hook.url)?;
        let secret = self.store.decrypt_opt(&hook.secret_enc);
        let payload = serde_json::json!({
            "app": "OpenStream TWS",
            "version": env!("CARGO_PKG_VERSION"),
            "webhookId": hook.id,
            "event": "webhook.test",
            "timestamp": chrono::Utc::now().to_rfc3339(),
        });
        let res = deliver_once(&self.client, &hook.url, secret.as_deref(), &payload).await;
        let status_str = match &res {
            Ok(code) => format!("ok:{code}"),
            Err(err) => format!("err:{err}"),
        };
        let _ = self.store.record_webhook_delivery(&hook.id, &status_str).await;
        res
    }
}

pub fn webhook_matches_event(hook: &WebhookRecord, ev: &ReleaseEvent) -> bool {
    let type_ok = hook.events.is_empty()
        || hook
            .events
            .iter()
            .any(|e| e == "*" || e.eq_ignore_ascii_case(&ev.event_type));
    if !type_ok {
        return false;
    }
    if let Some(ref filter) = hook.query_filter {
        let needle = filter.trim().to_lowercase();
        if !needle.is_empty() && !ev.title.to_lowercase().contains(&needle) {
            return false;
        }
    }
    true
}

pub fn sign_webhook_payload(secret: &str, body: &[u8]) -> String {
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC accepts any key length");
    mac.update(body);
    format!("sha256={}", hex::encode(mac.finalize().into_bytes()))
}

async fn deliver_with_retry(
    client: &Client,
    url: &str,
    secret: Option<&str>,
    payload: &serde_json::Value,
) -> anyhow::Result<u16> {
    let mut last_err = anyhow::anyhow!("Webhook delivery failed");
    for (attempt, delay_secs) in [0u64, 2, 5].into_iter().enumerate() {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_secs(delay_secs)).await;
        }
        match deliver_once(client, url, secret, payload).await {
            Ok(code) => return Ok(code),
            Err(err) => last_err = err,
        }
    }
    Err(last_err)
}

async fn deliver_once(
    client: &Client,
    url: &str,
    secret: Option<&str>,
    payload: &serde_json::Value,
) -> anyhow::Result<u16> {
    validate_mirror_url(url)?;
    let body = serde_json::to_vec(payload)?;
    let mut req = client
        .post(url)
        .header("content-type", "application/json")
        .header("x-tws-event", "release.changes");
    if let Some(sec) = secret.filter(|s| !s.is_empty()) {
        req = req.header("x-tws-signature-256", sign_webhook_payload(sec, &body));
    }
    let resp = req.body(body).send().await?;
    let code = resp.status().as_u16();
    if resp.status().is_success() {
        Ok(code)
    } else {
        anyhow::bail!("HTTP {code}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_payload_deterministically_with_hmac_sha256() {
        let sig = sign_webhook_payload("super-secret", br#"{"ok":true}"#);
        assert!(sig.starts_with("sha256="));
        assert_eq!(sig.len(), 7 + 64);
        assert_eq!(sig, sign_webhook_payload("super-secret", br#"{"ok":true}"#));
        assert_ne!(sig, sign_webhook_payload("other-secret", br#"{"ok":true}"#));
    }

    #[test]
    fn matches_webhook_event_type_and_query_filter() {
        let hook = WebhookRecord {
            id: "w1".to_string(),
            name: "AniSync".to_string(),
            url: "https://anisync.ru/webhook".to_string(),
            enabled: true,
            events: vec!["release.episodes_added".to_string()],
            query_filter: Some("frieren".to_string()),
            secret_enc: None,
            created_at: chrono::Utc::now(),
            last_delivery_at: None,
            last_status: None,
        };
        let ev_match = ReleaseEvent {
            cursor: 1,
            event_type: "release.episodes_added".to_string(),
            release_id: "tws:1".to_string(),
            indexer: "RuTor".to_string(),
            indexer_id: 1,
            title: "Sousou no Frieren S01E01-12".to_string(),
            guid: None,
            info_hash: None,
            magnet_url: None,
            size: None,
            seeders: None,
            episodes_label: Some("1-12".to_string()),
            created_at: String::new(),
        };
        assert!(webhook_matches_event(&hook, &ev_match));

        let mut ev_wrong_type = ev_match.clone();
        ev_wrong_type.event_type = "release.created".to_string();
        assert!(!webhook_matches_event(&hook, &ev_wrong_type));

        let mut ev_wrong_title = ev_match;
        ev_wrong_title.title = "Dune 2024".to_string();
        assert!(!webhook_matches_event(&hook, &ev_wrong_title));
    }
}
