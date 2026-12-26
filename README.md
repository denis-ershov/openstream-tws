# OpenStream TWS

Лёгкий Rust API-first поисковый движок и шлюз к торрент-трекерам (*Torrent Watch Service*) — быстрая замена Prowlarr для **AniSync**, Sonarr, Radarr, qBittorrent и AI-агентов, со встроенной веб-админкой, SQLite (WAL) историей изменений и нулевыми обязательными внешними зависимостями.

## Возможности (`v0.3.0`)
- **OpenStream TWS Native API v1:**
  - `GET /api/tws/v1/search` — структурированный поиск с `openstream-release-parser` v2.0 (разрешение, явный `DynamicRange` DV/HDR10+/SDR/Unknown, источник, видео/аудиокодеки, каналы, сезон/серии и абсолютная нумерация аниме, озвучки, студии, релиз-группы, `PROPER`/`REPACK`/`REMUX`, `confidence`), дедупликацией по `infoHash` (`?dedupe=true`) и стабильным `releaseId`.
  - `GET /api/tws/v1/search/stream` — потоковый SSE-поиск с мгновенной выдачей частичных результатов по мере ответа трекеров.
  - `GET /api/tws/v1/changes?cursor=...`, `GET /api/tws/v1/recent`, `GET /api/tws/v1/rss` — встроенный SQLite (WAL) трекинг изменений (`release.created`, `release.updated`, `release.episodes_added`, `release.infohash_changed`).
  - `GET /api/tws/v1/trackers`, `GET /api/tws/v1/parse`, `GET /api/tws/v1/openapi.json` (OpenAPI 3.1).
- **Adaptive Transport Engine & Tracker Health:** пул долгоживущих HTTP-клиентов (`ClientPool`), классификатор ответов (`AccessState`: `401/403/429/CAPTCHA/Challenge/SessionExpired`), авто-перелогин `1×`, адаптивный `Retry-After` backoff, cancellation-safe Singleflight, общий search deadline и сводная панель здоровья трекеров в Admin UI.
- **Prowlarr-compatible REST API & Torznab XML:** `/api/v1/system/status`, `/api/v1/search` (с `?includeMetadata=true`), `/{indexerId}/download`, `/torznab/all/api`, `/torznab/{indexerId}/api`.
- **Наблюдаемость и AI:** Prometheus-метрики (`GET /metrics`), встроенный MCP Server (`POST /mcp`, JSON-RPC 2.0) и feature-detected WebMCP в Admin UI.
- **Расширяемость:** 8 встроенных трекеров (`RuTor`, `NoNaMe Club`, `BigFANGroup`, `Kinozal (M)`, `RuTracker.org`, `seleZen`, `RiperAM`, `torrent.by`) + декларативные YAML-адаптеры из `<TWS_DATA_DIR>/trackers/*.yaml` (см. [docs/declarative-tracker.example.yaml](docs/declarative-tracker.example.yaml)) без пересборки.
- **Безопасность:** production-гейт слабых дефолтов, `SafeDnsResolver` + redirect-проверки от SSRF/DNS rebinding, потоковый лимит `10 MiB` + bencode-валидация `.torrent`, in-memory SHA-256 индекс API-ключей (`AES-256-GCM` at rest), CSP/CSRF/`SameSite=Strict`, brute-force rate limit с `TWS_TRUSTED_PROXIES`.

## Быстрый старт

```bash
cp .env.example .env
# Обязательно задайте стойкие TWS_ADMIN_PASSWORD и TWS_MASTER_KEY
docker compose up -d --build
```

Локально через Cargo (development mode):
```bash
cargo run
```

Админка откроется на `http://localhost:9117`.

## Подключение к AniSync

```env
TWS_URL=http://openstream-tws:9117
TWS_API_KEY=<ключ из раздела «API и клиенты»>
# Или как drop-in замена Prowlarr:
PROWLARR_URL=http://openstream-tws:9117
PROWLARR_API_KEY=<ключ из раздела «API и клиенты»>
```

## Документация
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
- [docs/API_ARCHITECTURE.md](docs/API_ARCHITECTURE.md)
- [docs/ROADMAP.md](docs/ROADMAP.md)
- [docs/CHANGELOG.md](docs/CHANGELOG.md)
