# Архитектура OpenStream TWS

> **Версия:** `1.1.2` (Настраиваемый автотест трекеров, Zero-Drop Reliability & Gateway Hardening)  
> **Обновлено:** 2026-12-27

## 1. Назначение и границы
**OpenStream TWS** (*Torrent Watch Service*) — лёгкий, API-first поисковый движок и автономный сервис мониторинга релизов на Rust (`Axum 0.8` + `Tokio`), объединяющий в одном статическом бинарнике без обязательных внешних зависимостей:
- управление трекерами и адаптивный транспорт,
- структурированный парсинг метаданных (`openstream-release-parser` v2.0),
- автономный мониторинг изменений (`Tracker Feed Engine` + SQLite WAL + Webhooks),
- декларативные YAML-адаптеры с горячей перезагрузкой без пересборки,
- Prowlarr API, Torznab XML, OpenAPI 3.1, Prometheus `/metrics` и MCP / WebMCP.

Прикладная бизнес-логика (watchlist, уведомления пользователям, предпочтения) намеренно оставлена клиентам (например, **AniSync**).

## 2. Компоненты и поток данных

```text
AniSync / Sonarr / Radarr / AI Agents (MCP) / Admin UI (RU/EN + WebMCP)
        │
        ▼
  HTTP Layer + Security Middleware (CSP, CSRF, Login RL, Trusted Proxy IP, Same-Origin CORS)
  ├── TWS Native API v1 (/api/tws/v1/search, /search/stream SSE, /trackers, /parse, /changes, /recent, /rss, /openapi.json)
  ├── Prowlarr API (/api/v1/*, /{id}/download)
  ├── Torznab XML (/torznab/*)
  ├── Prometheus Metrics (/metrics)
  ├── MCP Server (GET/POST /mcp · JSON-RPC 2.0 · tools + resources + prompts)
  └── Admin API + Embedded UI (/api/admin/*, /search, /trackers, /history, /parser, /clients, /system)
        │
        ▼
  SearchEngine (Memory-Weighted Moka Cache с ключом по categories и post-cache limit · Cancellation-Safe Singleflight · Search Deadline · Semaphore · Circuit Breaker · Per-HTTP Governor RL)
  + TrackerFeedEngine (инкрементальный catch-up через adapter.fetch_latest_page() до 3 стр. + gap_detected + единая атомарная SQLite-транзакция с ACK)
  + TrackerAutoTester (настраиваемый планировщик проверки трекеров: search/diagnose, интервал 5–1440 мин, авто-перелогин, авто-отключение после N сбоев, история прогонов)
  + openstream-release-parser (standalone workspace crate v2.0, WASM-ready)
        │
        ├──► Adaptive Transport Engine (src/transport/)
        │    ├── ClientPool (double-checked locking, долгоживущие reqwest::Client по трекеру)
        │    ├── ExternalGatewayClient (src/transport/gateway.rs — FlareSolverr v3/Byparr/OpenStream Gateway, GatewayDnsResolver, фильтрация expired/foreign cookies + UA handoff)
        │    ├── SafeDnsResolver + Safe RedirectPolicy (SSRF/DNS-rebinding защита)
        │    ├── Streamed body limits (read_body_limited / read_body_prefix) + семантический BEP-3/BEP-52 валидатор .torrent
        │    ├── ResponseClassifier → AccessState (401/403/429/CAPTCHA/Challenge/SessionExpired)
        │    ├── Tracker Diagnostics (256 КБ префикс + проверка поиска + живой тест External Gateway) + мастер импорта Cookie
        │    └── 1× Auto-Relogin при SessionExpired + адаптивный Retry-After backoff
        │
        ├──► Tracker Adapters (8 встроенных + hot-reload YAML-адаптеры из /data/trackers/*.yaml + встроенный каталог)
        │    (RuTor · NNMClub · BigFANGroup · Kinozal · RuTracker · seleZen · RiperAM · torrent.by)
        │
        ├──► StateStore (/data/state.json · атомарная запись · AES-256-GCM · in-memory SHA-256 индекс API-ключей · Webhooks · session_user_agent)
        ├──► ReleaseHistoryStore (/data/history.db · SQLite WAL · listing_id / content_id / revision / EpisodeSet · atomic feed_checkpoints · Transactional Outbox webhook_deliveries)
        └──► WebhookDispatcher (SQLite Transactional Outbox · параллельная доставка ≤ 8 · HMAC-SHA256 · backoff + dead_letter + retry)
```

## 3. Безопасность и модель угроз
- **API-ключи:** зашифрованы (`AES-256-GCM`), поддерживают `scopes` (`search`, `download`, `read_trackers`), проверяются за `O(1)` через in-memory SHA-256 индекс без `write`-lock и без AES-расшифровки на каждый запрос.
- **Production-гейт (`AppConfig::validate_startup`):** в production-режиме (`TWS_ENV=production` или `TWS_COOKIE_SECURE=true`) запрещён запуск со слабым паролем администратора или стандартным `TWS_MASTER_KEY`.
- **Админка, сессии и доверенные прокси:** `HttpOnly; SameSite=Strict` (`Secure` при HTTPS), TTL 7 дней, brute-force защита (`5 / 15м`), обязательный `X-CSRF-Token`, проверка `ConnectInfo<SocketAddr>` против `TWS_TRUSTED_PROXIES`.
- **SSRF-защита и модель угроз прокси-режима:**
  - В прямом режиме `SafeDnsResolver` проверяет каждый резолвленный IP против loopback / RFC1918 / link-local / CGNAT / ULA; `RedirectPolicy` проверяет каждый хоп редиректа (для `download` — только хосты зеркал или `magnet:`);
  - В режиме внешнего прокси (`proxy_url` / `external_gateway_url`) DNS-резолв целевых хостов выполняется прокси-сервером — поэтому внешний прокси должен быть доверенным или иметь собственные egress-правила; при сохранении URL прокси/шлюза блокируются cloud metadata и link-local адреса (`169.254.0.0/16`, `metadata.google.internal`, `fe80::/10`), при этом поддерживаются локальные/Docker sidecar-прокси (например, Gluetun/Sing-box);
  - Webhooks проходят строгую `validate_mirror_url` + `SafeDnsResolver` + `RedirectPolicy::none()` и подписываются `HMAC-SHA256` (`X-TWS-Signature-256`).
- **Ресурсные лимиты и изоляция I/O:**
  - Moka-кэш ограничен по объёму памяти (`TWS_CACHE_MAX_MB`, по умолчанию `16 MiB`);
  - Потоковое чтение `read_body_limited` (`10 MiB` `.torrent`, `8 MiB` HTML) + BEP-3/BEP-52 валидация;
  - SQLite WAL: выделенный поток записи `tws-history-writer` (очередь `64` батча + `tws_history_dropped_batches_total`) и `spawn_blocking` на все чтения;
  - Per-HTTP-request `governor` rate limiting; `bypass_cache=true` не обходит cooldown трекера.

## 4. Архитектурное решение по плагинам и лёгкости
- Для независимого добавления и обновления трекеров без пересборки используются **декларативные YAML-адаптеры с горячей перезагрузкой (Hot-Reload)** и встроенным каталогом шаблонов. Тяжёлый WASM-рантайм (`wasmtime`/`wasmer`) намеренно **не** встроен в бинарник, чтобы сохранить размер бинарника `~10 МБ` и потребление RAM `~10–18 МБ`.
- Парсер метаданных вынесен в чистый zero-C crate `crates/openstream-release-parser`, готовый к независимой сборке и компиляции в WASM для веб-клиентов.
