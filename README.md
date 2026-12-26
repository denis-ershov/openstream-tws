# OpenStream TWS

**OpenStream TWS** (*Torrent Watch Service*) — лёгкий, API-first поисковый движок и автономный сервис мониторинга торрент-релизов на Rust. Быстрая замена Prowlarr для **AniSync**, Sonarr, Radarr, qBittorrent и AI-агентов (MCP) в одном бинарнике без PostgreSQL, Redis, Node.js и браузера.

## Фактическая производительность (`v1.0.0 --release`)

| Метрика | Результат |
|---|---|
| Размер бинарника (включая SQLite, rustls, UI) | **`~10.1 МБ`** |
| Холодный запуск | **`~0.56 сек`** |
| RAM в простое (Working Set / Private) | **`~9.3 МБ`** / `2.8 МБ` |
| RAM при активном поиске + 100 req | **`~18.1 МБ`** / `7.1 МБ` |
| Ответ из кэша (123 релиза + парсинг + dedupe) | **`p50 = 2.6 мс`**, **`p95 = 6.7 мс`** |
| Обязательные внешние сервисы | **`0`** |

## Возможности (`v1.0.0`)
- **OpenStream TWS Native API v1:** структурированный поиск с `openstream-release-parser` v2.0 (отдельный WASM-ready crate), дедупликация по `infoHash` (`?dedupe=true`), стабильный `releaseId`, SSE Streaming Search (`/api/tws/v1/search/stream`), OpenAPI 3.1 (`/api/tws/v1/openapi.json`).
- **Autonomous Release Monitoring:** фоновый **Tracker Feed Engine** (`TWS_FEED_INTERVAL_SECS`) + встроенный **SQLite (WAL)** (`/api/tws/v1/changes?cursor=...`, `/recent`, `/rss`) + подписанные **HMAC-SHA256 Webhooks** с SSRF-защитой и retry.
- **Adaptive Transport & Diagnostics:** `ClientPool`, `AccessState` + `ResponseClassifier`, авто-перелогин `1×`, per-HTTP rate limiting, глубокая диагностика `403`/CF-Ray/TLS и мастер импорта Cookie (`Cookie:`, `Copy as cURL`, JSON).
- **Plugin Ecosystem (Hot-Reload YAML):** 8 встроенных трекеров (`RuTor`, `NoNaMe Club`, `BigFANGroup`, `Kinozal (M)`, `RuTracker.org`, `seleZen`, `RiperAM`, `torrent.by`) + встроенный каталог и горячая перезагрузка пользовательских YAML-адаптеров без пересборки.
- **Drop-in совместимость и AI:** Prowlarr REST API (`/api/v1/*`, `/{id}/download`), Torznab XML (`/torznab/*`), Prometheus (`/metrics`), полный MCP Server (`GET/POST /mcp`: `tools`, `resources`, `prompts`) и WebMCP.
- **Безопасность:** production-гейт слабых дефолтов, `SafeDnsResolver` + redirect SSRF-защита, потоковый лимит `10 MiB` + BEP-3/BEP-52 валидация `.torrent`, memory-weighted Moka cache, in-memory SHA-256 индекс API-ключей (`AES-256-GCM` at rest), CSP/CSRF/`SameSite=Strict`, brute-force защита с `TWS_TRUSTED_PROXIES`.

## Быстрый старт

```bash
cp .env.example .env
# Задайте стойкие TWS_ADMIN_PASSWORD и TWS_MASTER_KEY
docker compose up -d --build
```

Локально через Cargo (development mode):
```bash
cargo run
```

Админка откроется на `http://localhost:9117` (`/search`, `/trackers`, `/history`, `/parser`, `/clients`, `/system`).

## Документация
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
- [docs/API_ARCHITECTURE.md](docs/API_ARCHITECTURE.md)
- [docs/ROADMAP.md](docs/ROADMAP.md)
- [docs/CHANGELOG.md](docs/CHANGELOG.md)
- [docs/declarative-tracker.example.yaml](docs/declarative-tracker.example.yaml)
