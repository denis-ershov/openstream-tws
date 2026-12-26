# Архитектура OpenStream TWS

## 1. Назначение и границы
**OpenStream TWS** — лёгкий API-first шлюз к торрент-трекерам на Rust (Axum + Tokio), предназначенный для замены Prowlarr в AniSync и работы с \*arr-клиентами (Sonarr, Radarr, Bazarr, qBittorrent) через Torznab.

Сервис намеренно **не** дублирует бизнес-логику клиентов: не хранит индекс раздач, не ведёт watchlist, не парсит качество/озвучки и не отправляет уведомления.

## 2. Компоненты и поток данных

```text
AniSync / Sonarr / Radarr / Admin UI (RU/EN)
        │
        ▼
  HTTP Layer + Security Middleware (CSP, CSRF, Login Rate-Limit, Same-Origin CORS)
  ├── TWS Native API v1 (/api/tws/v1/search, /trackers, /parse)
  ├── Prowlarr API (/api/v1/*, /{id}/download)
  ├── Torznab XML (/torznab/*)
  └── Admin API + Embedded UI (/api/admin/*, /)
        │
        ▼
  SearchEngine (Moka TTL Cache · Singleflight · Circuit Breaker · Governor RL)
  + ReleaseMetadata Parser (качество, HDR/DV, кодек, сезон/серии, озвучки, студии, субтитры)
        │
        ▼ (parallel per-tracker tasks, failover mirrors, per-tracker HTTP/SOCKS5 proxy)
  TrackerAdapter (RuTor · NNMClub · BigFANGroup · Kinozal · RuTracker · seleZen · RiperAM · torrent.by)
        │
        ▼
  StateStore (/data/state.json, атомарная запись, AES-256-GCM для паролей, кук и API-ключей)
```

## 3. Безопасность
- **API-ключи:** хранятся в `state.json` зашифрованными (`AES-256-GCM`), поддерживают `scopes` (`search`, `download`, `read_trackers`), проверяются через `SHA-256` + constant-time сравнение; в Admin UI маскируются по умолчанию и раскрываются с записью в аудит-лог.
- **Админка и сессии:** `HttpOnly; SameSite=Strict` (`Secure` при HTTPS / `TWS_COOKIE_SECURE=true`), TTL 7 дней, защита от перебора паролей (`5 попыток / 15 мин` по IP → `429 Retry-After`), обязательный `X-CSRF-Token` для всех мутирующих запросов, отзыв всех сессий одной кнопкой и панель Security Posture.
- **HTTP Security Headers & CORS:** CSP (`default-src 'self'`), `X-Frame-Options: DENY`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, `Cache-Control: no-store` на `/api/*`, строгий same-origin CORS по умолчанию (опциональный allowlist `TWS_CORS_ORIGINS`).
- **SSRF-защита:** при сохранении зеркал в админке блокируются loopback, private RFC1918, link-local/metadata IP и не-HTTP(S) схемы; при скачивании `/{indexerId}/download` проверяется принадлежность хоста настроенным зеркалам и лимит 10 МиБ.

## 4. Эксплуатационные особенности
- Один статический бинарник без внешних зависимостей (БД, Redis, браузер).
- Для 4 трекеров (`NoNaMe Club`, `BigFANGroup`, `Kinozal`, `RuTracker`) используется кодировка `windows-1251` как для HTML-ответов, так и для URL/form-кодирования поисковых запросов (`encoding_rs`).
- Для трекеров с проблемным/истёкшим TLS-сертификатом (например, `torrent.by`) поддерживается изолированный per-tracker флаг `allow_insecure_tls`, не ослабляющий проверку TLS для остальных трекеров.
- Встроенный UI (`rust-embed`, `src/api/ui.rs`) использует SPA-маршрутизацию (`/search`, `/trackers`, `/clients`, `/system`), `Cache-Control: no-store` для HTML и автоматический content-hash cache-busting `?v=<version-hash>` с `immutable` для CSS/JS/SVG — это исключает рассинхрон ассетов за Cloudflare и браузерным кешем.
- Рекомендуется запускать контейнер с явными DNS (`1.1.1.1`, `8.8.8.8`) и при необходимости указывать per-tracker `SOCKS5`/`HTTP` прокси прямо в админке.
