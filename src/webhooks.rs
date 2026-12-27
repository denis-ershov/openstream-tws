use std::sync::Arc;
use std::time::Duration;

use hmac::{Hmac, Mac};
use reqwest::Client;
use sha2::Sha256;
use tokio::sync::{Notify, Semaphore};
use tokio::task::JoinSet;

use crate::history::{ReleaseEvent, ReleaseHistoryStore, WebhookDeliveryRecord};
use crate::models::WebhookRecord;
use crate::security::validate_mirror_url;
use crate::storage::StateStore;
use crate::transport::client::SafeDnsResolver;

type HmacSha256 = Hmac<Sha256>;

const OUTBOX_POLL_INTERVAL_SECS: u64 = 3;
const OUTBOX_BATCH_SIZE: usize = 32;
const OUTBOX_MAX_CONCURRENCY: usize = 8;

/// Выделенный надёжный диспетчер Webhooks на базе SQLite Transactional Outbox:
/// - все доставки сохраняются в `webhook_deliveries` в одной транзакции с `release_events` (не теряются при рестарте),
/// - параллельная доставка подписчикам (до 8 одновременно),
/// - HMAC-SHA256 подпись + SSRF-защита (`SafeDnsResolver` + запрет редиректов),
/// - экспоненциальный backoff (5с → 20с → 60с → 300с → 900с) и переход в `dead_letter` с возможностью ручного повтора.
pub struct WebhookDispatcher {
    store: Arc<StateStore>,
    history: Arc<ReleaseHistoryStore>,
    notify: Arc<Notify>,
    client: Client,
}

impl WebhookDispatcher {
    pub fn spawn(store: Arc<StateStore>, history: Arc<ReleaseHistoryStore>) -> Arc<Self> {
        let client = Client::builder()
            .timeout(Duration::from_secs(8))
            .connect_timeout(Duration::from_secs(4))
            .dns_resolver(Arc::new(SafeDnsResolver))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("OpenStream-TWS/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("webhook http client");

        let notify = Arc::new(Notify::new());
        let dispatcher = Arc::new(Self {
            store: Arc::clone(&store),
            history: Arc::clone(&history),
            notify: Arc::clone(&notify),
            client: client.clone(),
        });

        let bg = Arc::clone(&dispatcher);
        tokio::spawn(async move {
            let mut ticks: u64 = 0;
            loop {
                tokio::select! {
                    _ = bg.notify.notified() => {}
                    _ = tokio::time::sleep(Duration::from_secs(OUTBOX_POLL_INTERVAL_SECS)) => {}
                }
                bg.process_due_batch().await;
                ticks = ticks.wrapping_add(1);
                // Периодическая очистка истории доставок (retention: 14д delivered / 30д dead_letter)
                if ticks.is_multiple_of(1200) {
                    let hist = Arc::clone(&bg.history);
                    let _ = tokio::task::spawn_blocking(move || {
                        let _ = hist.prune_webhook_deliveries(14, 30);
                    })
                    .await;
                }
            }
        });

        dispatcher
    }

    /// Будит фоновый воркер сразу после записи новых задач в `webhook_deliveries`.
    pub fn wake(&self) {
        self.notify.notify_one();
    }

    /// Выполняет один цикл параллельной отправки готовых задач из SQLite Outbox.
    pub async fn process_due_batch(&self) {
        let hist = Arc::clone(&self.history);
        let due = match tokio::task::spawn_blocking(move || {
            hist.due_webhook_deliveries(OUTBOX_BATCH_SIZE)
        })
        .await
        {
            Ok(Ok(items)) => items,
            _ => return,
        };
        if due.is_empty() {
            return;
        }

        let hooks = self.store.webhooks().await;
        let sem = Arc::new(Semaphore::new(OUTBOX_MAX_CONCURRENCY));
        let mut join_set = JoinSet::new();

        for delivery in due {
            let hook_opt = hooks.iter().find(|h| h.id == delivery.webhook_id).cloned();
            let store = Arc::clone(&self.store);
            let history = Arc::clone(&self.history);
            let client = self.client.clone();
            let sem_clone = Arc::clone(&sem);

            join_set.spawn(async move {
                let _permit = sem_clone.acquire().await.ok();
                deliver_outbox_item(&client, &store, &history, delivery, hook_opt).await;
            });
        }

        while join_set.join_next().await.is_some() {}
    }

    pub async fn send_test(&self, hook_id: &str) -> anyhow::Result<u16> {
        let hook = self
            .store
            .get_webhook_by_id(hook_id)
            .await
            .ok_or_else(|| anyhow::anyhow!("Webhook not found"))?;
        validate_mirror_url(&hook.url)?;
        let secret = self.store.webhook_secret(&hook.secret_enc)?;
        let payload = serde_json::json!({
            "app": "OpenStream TWS",
            "version": env!("CARGO_PKG_VERSION"),
            "webhookId": hook.id,
            "event": "webhook.test",
            "timestamp": chrono::Utc::now().to_rfc3339(),
        });
        let body = serde_json::to_vec(&payload)?;
        let res = deliver_raw(
            &self.client,
            &hook.url,
            secret.as_deref(),
            "webhook.test",
            &body,
        )
        .await;
        let status_str = match &res {
            Ok(code) => format!("ok:{code}"),
            Err((_, err)) => format!("err:{err}"),
        };
        let _ = self
            .store
            .record_webhook_delivery(&hook.id, &status_str)
            .await;
        res.map_err(|(_, msg)| anyhow::anyhow!(msg))
    }
}

async fn deliver_outbox_item(
    client: &Client,
    store: &Arc<StateStore>,
    history: &Arc<ReleaseHistoryStore>,
    delivery: WebhookDeliveryRecord,
    hook_opt: Option<WebhookRecord>,
) {
    let Some(hook) = hook_opt else {
        // Вебхук удалён — закрываем задачу в dead_letter
        let h = Arc::clone(history);
        let id = delivery.id;
        let max = delivery.max_attempts;
        let _ = tokio::task::spawn_blocking(move || {
            let _ = h.mark_webhook_failed(id, max, max, None, "Webhook deleted", 0);
        })
        .await;
        return;
    };

    if !hook.enabled {
        // Вебхук временно выключен — откладываем проверку на 5 минут
        let h = Arc::clone(history);
        let id = delivery.id;
        let attempts = delivery.attempts;
        let max = delivery.max_attempts;
        let _ = tokio::task::spawn_blocking(move || {
            let _ = h.mark_webhook_failed(
                id,
                attempts,
                max.max(attempts + 1),
                None,
                "Webhook disabled",
                300,
            );
        })
        .await;
        return;
    }

    let res = match store.webhook_secret(&hook.secret_enc) {
        Ok(secret) => {
            deliver_raw(
                client,
                &hook.url,
                secret.as_deref(),
                &delivery.event_type,
                delivery.payload_json.as_bytes(),
            )
            .await
        }
        Err(_) => Err((None, "Секрет подписи недоступен".to_string())),
    };
    match res {
        Ok(code) => {
            let h = Arc::clone(history);
            let id = delivery.id;
            let _ = tokio::task::spawn_blocking(move || {
                let _ = h.mark_webhook_delivered(id, code);
            })
            .await;
            let _ = store
                .record_webhook_delivery(&hook.id, &format!("ok:{code}"))
                .await;
        }
        Err((status_code, err_msg)) => {
            let next_attempt = delivery.attempts.saturating_add(1);
            let backoff = backoff_secs_for_attempt(next_attempt);
            let h = Arc::clone(history);
            let id = delivery.id;
            let max = delivery.max_attempts;
            let err_clone = err_msg.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let _ =
                    h.mark_webhook_failed(id, next_attempt, max, status_code, &err_clone, backoff);
            })
            .await;
            let _ = store
                .record_webhook_delivery(&hook.id, &format!("err:{err_msg}"))
                .await;
        }
    }
}

fn backoff_secs_for_attempt(attempt: u32) -> i64 {
    match attempt {
        0 | 1 => 5,
        2 => 20,
        3 => 60,
        4 => 300,
        _ => 900,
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
    let mut mac =
        HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC accepts any key length");
    mac.update(body);
    format!("sha256={}", hex::encode(mac.finalize().into_bytes()))
}

async fn deliver_raw(
    client: &Client,
    url: &str,
    secret: Option<&str>,
    event_header: &str,
    body: &[u8],
) -> Result<u16, (Option<u16>, String)> {
    validate_mirror_url(url).map_err(|e| (None, e.to_string()))?;
    let mut req = client
        .post(url)
        .header("content-type", "application/json")
        .header("x-tws-event", event_header);
    if let Some(sec) = secret.filter(|s| !s.is_empty()) {
        req = req.header("x-tws-signature-256", sign_webhook_payload(sec, body));
    }
    let resp = req
        .body(body.to_vec())
        .send()
        .await
        .map_err(|_| (None, "Ошибка доставки".to_string()))?;
    let code = resp.status().as_u16();
    if resp.status().is_success() {
        Ok(code)
    } else {
        Err((Some(code), format!("HTTP {code}")))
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
            listing_id: "tws:1".to_string(),
            content_id: None,
            revision: 2,
            indexer: "RuTor".to_string(),
            indexer_id: 1,
            title: "Sousou no Frieren S01E01-12".to_string(),
            guid: None,
            info_hash: None,
            previous_info_hash: None,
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
