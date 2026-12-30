<div align="center">

<img src="ui/favicon.svg" alt="Логотип OpenStream TWS" width="76" height="76" />

# OpenStream TWS

**Лёгкий, API-first поисковый движок торрентов и сервис мониторинга релизов на Rust.**

*Быстрая замена Prowlarr в одном бинарнике для **AniSync**, Sonarr, Radarr, qBittorrent и AI-агентов (MCP) — со структурированным парсингом метаданных, историей изменений на SQLite WAL, HMAC-вебхуками, горячей перезагрузкой YAML-адаптеров и нулём обязательных внешних сервисов.*

<p>
  <a href="https://github.com/denis-ershov/openstream-tws/actions/workflows/ci.yml"><img src="https://github.com/denis-ershov/openstream-tws/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="https://github.com/denis-ershov/openstream-tws/releases"><img src="https://img.shields.io/github/v/release/denis-ershov/openstream-tws?include_prereleases&style=flat-square&color=6366f1" alt="Release" /></a>
  <img src="https://img.shields.io/badge/Rust-2024-orange?style=flat-square&logo=rust" alt="Rust 2024" />
  <img src="https://img.shields.io/badge/Внешние%20зависимости-0-10b981?style=flat-square" alt="Zero External Deps" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-blue?style=flat-square" alt="MIT License" /></a>
</p>

[English](README.md) | **Русский**

</div>

---

## Фактическая производительность (`--release`)

| Метрика | Замер (`--release`) | Целевой бюджет |
| :--- | :--- | :--- |
| **Размер бинарника** (SQLite + rustls + встроенный UI) | **`~10.1 МБ`** | `≤ 50 МБ` |
| **Холодный запуск** | **`~0.56 сек`** | `≤ 1 сек` |
| **RAM в простое** (Working Set / Private) | **`~9.3 МБ`** / `2.8 МБ` | `10–25 МБ` |
| **RAM при активном поиске** (120+ раздач, 100 req) | **`~18.1 МБ`** / `7.1 МБ` | `30–80 МБ` |
| **Ответ из кэша** (парсинг + дедупликация) | **`p50 = 2.6 мс`** · **`p95 = 6.7 мс`** | `≤ 10 мс` |
| **Обязательные внешние сервисы** | **`0`** *(без PostgreSQL, Redis, Node.js, Chromium)* | `0` |

---

## Ключевые возможности (`v1.1.19`)

- **OpenStream TWS Native API v1 и `openstream-release-parser` v2.0:** отдельный WASM-ready crate разбирает название, год, сезон, диапазоны и абсолютную нумерацию серий аниме, разрешение, источник, кодек, `DynamicRange` (`DV`, `HDR10+`, `HDR`, `SDR` vs `Unknown`), аудиокодеки/каналы, типы озвучек (включая кириллические метки RuTor `| Д |`, `| Р |`, `| Л |`, `| А |`), студии озвучки, субтитры, `PROPER`/`REPACK`/`REMUX` и уверенность парсинга.
- **Drop-in совместимость:** Prowlarr REST API (`/api/v1/*`, `/{id}/download`), Torznab XML (`/torznab/all/api`, `/torznab/{id}/api`), OpenAPI 3.1 (`/api/tws/v1/openapi.json`) и Prometheus (`/metrics`).
- **Release Intelligence на SQLite WAL:** раздельные `listingId`, `contentId` (`btih:<infoHash>`), `revision` и структурированный `EpisodeSet` (`{ season, from, to, total }`), инкрементальная лента `GET /api/tws/v1/changes?cursor=...`, `/recent`, `/rss` и SSE Streaming Search (`/api/tws/v1/search/stream`).
- **Надёжные Webhooks (Transactional Outbox):** задачи доставки пишутся в SQLite (`webhook_deliveries`) в одной транзакции с `release_events` (переживают рестарт без потерь), параллельная доставка, `HMAC-SHA256` (`X-TWS-Signature-256`), backoff, `dead_letter` и ручной retry в админке.
- **Adaptive Transport & Diagnostics:** `ClientPool`, cancellation-safe Singleflight, memory-weighted Moka cache, пропуск не-IMDb трекеров на `imdbId`-only запросах, per-HTTP `governor` rate limiting с быстрым выходом при перегрузке, `Retry-After` / HTTP 503 cooldowns, сериализованный авто-перелогин `1×` (без шторма параллельных запросов в шлюз), мастер импорта Cookie (`Cookie:`, `Copy as cURL`, JSON), точная классификация CAPTCHA/challenge и доверенные внутренние шлюзы (`TWS_TRUSTED_GATEWAY_URLS`, Byparr / FlareSolverr) с seed `cf_clearance` + `User-Agent`, слиянием cookies и прямым GET-повтором после cookie-less шлюза.
- **8 встроенных трекеров + Hot-Reload YAML:** `RuTor`, `NoNaMe Club`, `BigFANGroup`, `Kinozal (M)`, `RuTracker.org`, `seleZen`, `RiperAM`, `torrent.by` + встроенный каталог и горячая перезагрузка кастомных YAML-адаптеров без пересборки.
- **Настраиваемый лёгкий автотест трекеров:** `TrackerAutoTester` (в режиме `search` забирает максимум `1` раздачу с трекера без записи в историю и кэш; режим `diagnose`; авто-перелогин; авто-отключение после N сбоев), а `TrackerFeedEngine` по умолчанию работает только по запросу (`TWS_FEED_INTERVAL_SECS=0`).
- **AI-интеграция (MCP + WebMCP):** встроенный Streamable HTTP JSON-RPC 2.0 MCP-сервер (`GET`/`POST /mcp`: `tools`, `resources`, `prompts`) и WebMCP.
- **Встроенная админка (RU / EN):** Light / Dark / System тема, маршруты `/search`, `/trackers`, `/history`, `/parser`, `/clients`, `/system`, строгий CSP.

---

## Быстрый старт

```bash
git clone https://github.com/denis-ershov/openstream-tws.git
cd openstream-tws
cp .env.example .env
# Задайте стойкие TWS_ADMIN_PASSWORD (≥ 12 символов) и TWS_MASTER_KEY (32+ символа)
docker compose up -d --build
```

Локальный запуск в режиме разработки:
```bash
cargo run
```

Админка откроется на `http://localhost:9117`.

---

## Документация

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — архитектура, транспорт и модель угроз
- [docs/API_ARCHITECTURE.md](docs/API_ARCHITECTURE.md) — спецификация всех API (Native, Prowlarr, Torznab, MCP, Admin)
- [docs/ROADMAP.md](docs/ROADMAP.md) — дорожная карта и ресурсный бюджет
- [docs/TRACKER_SETUP.md](docs/TRACKER_SETUP.md) — первичный импорт аккаунтов трекеров через Docker secrets
- [docs/CHANGELOG.md](docs/CHANGELOG.md) — журнал изменений
- [docs/declarative-tracker.example.yaml](docs/declarative-tracker.example.yaml) — пример декларативного YAML-адаптера
- [SECURITY.md](SECURITY.md) · [CONTRIBUTING.md](CONTRIBUTING.md) · [LICENSE](LICENSE)
