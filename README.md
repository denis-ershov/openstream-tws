# OpenStream TWS

Лёгкий Rust-шлюз к торрент-трекерам (drop-in замена Prowlarr для AniSync, Sonarr, Radarr и qBittorrent) со встроенной веб-админкой, без отдельной БД, Redis и браузера.

## Возможности
- **OpenStream TWS Native API v1:** `/api/tws/v1/search`, `/api/tws/v1/trackers`, `/api/tws/v1/parse` — структурированный поиск с распарсенными метаданными (разрешение, HDR/DV, источник, кодек, сезон/серии, типы и языки озвучек, студии, субтитры) и серверной фильтрацией (`quality`, `hdr`, `audio`, `studio`, `subtitles`, `season`, `min_seeders`, `sort`).
- **Prowlarr-compatible REST API:** `/api/v1/system/status`, `/api/v1/search` (с опциональным `?includeMetadata=true`), `/{indexerId}/download`, `/ping`.
- **Torznab XML API:** `/torznab/all/api` и `/torznab/{indexerId}/api` (`caps`, `search`, `tvsearch`, `movie`).
- **Локализованная Admin UI (RU / EN) + Management API (`/api/admin/*`):** поиск с фильтрами и чипами метаданных, управление 8 трекерами, API-ключи со scopes и шифрованием `AES-256-GCM`, панель Security Posture и аудит-логи.
- **Безопасность:** Security Headers (CSP, `X-Frame-Options: DENY`, `nosniff`), строгий same-origin CORS (опциональный allowlist), CSRF-токены (`X-CSRF-Token`), `HttpOnly; SameSite=Strict` cookies, защита от брутфорса входа (5 попыток / 15 мин), SSRF-валидация зеркал и скачивания `.torrent`.
- **8 встроенных трекеров:** RuTor, NoNaMe Club, BigFANGroup, Kinozal (M), RuTracker.org, seleZen, RiperAM, torrent.by (поддержка `UTF-8` и `windows-1251`, опциональный per-tracker `allow_insecure_tls`).
- **Надёжность и скорость:** параллельный поиск, Singleflight, Moka TTL-кэш, per-tracker rate limiting (`governor`), circuit breaker, failover по зеркалам, персистентные зашифрованные сессии (`AES-256-GCM`).

## Быстрый старт

```bash
cp .env.example .env
# Отредактируйте TWS_ADMIN_PASSWORD и TWS_MASTER_KEY
docker compose up -d --build
```

Локально через Cargo:
```bash
cargo run
```

Админка откроется на `http://localhost:9117`.

## Подключение к AniSync

```env
PROWLARR_URL=http://openstream-tws:9117
PROWLARR_API_KEY=<ключ из раздела «API и клиенты»>
```

## Документация
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
- [docs/API_ARCHITECTURE.md](docs/API_ARCHITECTURE.md)
- [docs/CHANGELOG.md](docs/CHANGELOG.md)
