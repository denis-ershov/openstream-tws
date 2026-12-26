# Архитектура OpenStream TWS

> **Версия:** `0.3.1`  
> **Обновлено:** 2026-12-26

## 1. Назначение и границы
**OpenStream TWS** (*Torrent Watch Service*) — лёгкий, API-first поисковый движок и шлюз к торрент-трекерам на Rust (`Axum 0.8` + `Tokio`), предназначенный для замены Prowlarr в AniSync, работы с \*arr-клиентами (Sonarr, Radarr, Bazarr, qBittorrent) и AI-агентами (MCP).

Сервис намеренно **не** дублирует бизнес-логику клиентов (watchlist, уведомления, пользовательские предпочтения остаются в AniSync) и работает с **нулевыми обязательными внешними зависимостями** (без PostgreSQL, Redis, Node.js и headless-браузеров).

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
  ├── MCP Server (POST /mcp · JSON-RPC 2.0)
  └── Admin API + Embedded UI (/api/admin/*, /)
        │
        ▼
  SearchEngine (Moka TTL Cache · Cancellation-Safe Singleflight · Search Deadline · Semaphore · Circuit Breaker · Governor RL)
  + openstream-release-parser (standalone workspace crate v2.0, WASM-ready)
        │
        ├──► Adaptive Transport Engine (src/transport/)
        │    ├── ClientPool (долгоживущие reqwest::Client по трекеру)
        │    ├── SafeDnsResolver + Safe RedirectPolicy (SSRF/DNS-rebinding защита)
        │    ├── Streamed body limits + структурный bencode-валидатор .torrent
        │    ├── ResponseClassifier → AccessState (401/403/429/CAPTCHA/Challenge/SessionExpired)
        │    └── 1× Auto-Relogin при SessionExpired + адаптивный Retry-After backoff
        │
        ├──► Tracker Adapters (8 встроенных + декларативные YAML-адаптеры из /data/trackers/*.yaml)
        │    (RuTor · NNMClub · BigFANGroup · Kinozal · RuTracker · seleZen · RiperAM · torrent.by)
        │
        ├──► StateStore (/data/state.json · атомарная запись · AES-256-GCM · in-memory SHA-256 индекс API-ключей)
        └──► ReleaseHistoryStore (/data/history.db · встроенный SQLite WAL · события изменений и недавние раздачи)
```

## 3. Безопасность
- **API-ключи:** хранятся в `state.json` зашифрованными (`AES-256-GCM`), поддерживают `scopes` (`search`, `download`, `read_trackers`), проверяются за `O(1)` через in-memory SHA-256 индекс без захвата `write`-lock на `PersistedState` и без AES-расшифровки на каждый запрос; в Admin UI маскируются и раскрываются с записью в аудит-лог.
- **Production-гейт конфигурации (`AppConfig::validate_startup`):** в production-режиме (`TWS_ENV=production` или `TWS_COOKIE_SECURE=true`) сервис отказывается запускаться со слабым/дефолтным паролем администратора или стандартным `TWS_MASTER_KEY`.
- **Админка, сессии и доверенные прокси:** `HttpOnly; SameSite=Strict` (`Secure` при HTTPS), TTL 7 дней, защита от брутфорса (`5 попыток / 15 мин` по IP → `429 Retry-After`), обязательный `X-CSRF-Token`, проверка `ConnectInfo<SocketAddr>` против `TWS_TRUSTED_PROXIES` (по умолчанию доверяем `X-Forwarded-For` только от локальных/приватных прокси), отзыв всех сессий одной кнопкой и панель Security Posture.
- **HTTP Security Headers & CORS:** CSP (`default-src 'self'`), `X-Frame-Options: DENY`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, `Cache-Control: no-store` на `/api/*` и `/torznab/*`, строгий same-origin CORS по умолчанию (allowlist `TWS_CORS_ORIGINS`).
- **SSRF-защита, модель угроз прокси и лимиты памяти:**
  - В прямом режиме `SafeDnsResolver` проверяет каждый резолвленный IP против loopback / RFC1918 / link-local / CGNAT / ULA (защита от DNS rebinding);
  - **Модель угроз в режиме внешнего прокси:** при заданном `proxy_url` DNS-резолв целевых хостов выполняется прокси-сервером (для `socks5h://` и HTTP CONNECT), поэтому `SafeDnsResolver` в этом режиме отключён — внешний прокси должен быть доверенным или иметь собственные egress-правила. При сохранении `proxy_url` блокируются cloud metadata / link-local адреса (`169.254.0.0/16`, `metadata.google.internal`, `fe80::/10`), при этом разрешены локальные/Docker sidecar-прокси (например, Gluetun/Sing-box).
  - `RedirectPolicy` проверяет каждый хоп редиректа (до 5 хопов; для `/{indexerId}/download` допускаются только хосты из настроенных зеркал или `magnet:`);
  - потоковое чтение `read_body_limited` прерывает загрузку до выделения буфера при превышении лимитов (`10 MiB` для `.torrent`, `8 MiB` для HTML) + семантическая BEP-3/BEP-52 валидация `.torrent` (словарь `info` с `name`, `piece length > 0`, корректным `pieces` и `length`/`files` либо v2 `meta version == 2` + `file tree`).
- **Ресурсные лимиты и изоляция I/O:**
  - Moka-кэш ограничен по оценочному объёму памяти (`TWS_CACHE_MAX_MB`, по умолчанию `16 MiB` через `.weigher(...)`);
  - запись релизов в SQLite WAL выполняется через выделенный фоновый поток с ограниченной очередью (`64` батча, `try_send` backpressure + метрика `tws_history_dropped_batches_total`); все чтения SQLite из HTTP/MCP обработчиков выполняются через `tokio::task::spawn_blocking`;
  - per-tracker rate limiter (`governor`) списывает токен перед каждым отдельным HTTP-запросом (`login`, `search`, зеркала, retry), а `bypass_cache=true` не обходит активный cooldown трекера (`429 Retry-After` / Circuit Breaker).

## 4. Эксплуатационные особенности
- Один статический бинарник (со встроенным `--healthcheck` для Docker без `curl`) и встроенный SQLite (WAL) в `/data/history.db` (автоматическая ротация окна до 20 000 событий).
- Workspace-структура: парсер метаданных вынесен в независимый crate `crates/openstream-release-parser` (готов к использованию в AniSync, CLI и WASM).
- Расширяемость без пересборки: пользовательские трекеры можно описывать декларативно в `<TWS_DATA_DIR>/trackers/*.yaml` (см. [declarative-tracker.example.yaml](declarative-tracker.example.yaml)).
- Кодировки `UTF-8` и `windows-1251` (`encoding_rs`), изолированный per-tracker `allow_insecure_tls`, per-tracker HTTP/SOCKS5 прокси.
- Встроенный UI (`rust-embed`, `src/api/ui.rs`) использует SPA-маршрутизацию (`/search`, `/trackers`, `/history`, `/parser`, `/clients`, `/system`), `Cache-Control: no-store` для HTML и автоматический content-hash cache-busting `?v=<version-hash>` с `immutable` для CSS/JS/SVG.
