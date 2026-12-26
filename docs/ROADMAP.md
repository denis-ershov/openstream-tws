# Roadmap и план улучшений OpenStream TWS

> **Текущая версия:** `v0.3.0`  
> **Обновлено:** 2026-12-26  
> **Позиционирование:** *OpenStream TWS — Lightweight, API-first Torrent Discovery Engine written in Rust.*

---

## 1. Целевой ресурсный бюджет (инварианты проекта)

| Метрика | Целевой показатель |
|---|---|
| RAM в простое | `10–25 МБ` |
| RAM при активном поиске | `30–80 МБ` |
| Ответ из кэша (p95) | `≤ 10 мс` |
| Размер Docker-образа | `≤ 50 МБ` |
| Холодный запуск | `≤ 1 сек` |
| Обязательные внешние зависимости | `0` (без PostgreSQL, Redis, браузера в ядре) |

---

## 2. Реализовано в `v0.3.0` (полный Roadmap)

### Core Hardening (P0 + P1)
- [x] **Cancellation-safe Singleflight** (`src/engine.rs` — RAII `InflightGuard` + синхронный drop-cleanup).
- [x] **Строгая SSRF-защита (DNS + редиректы)** (`src/transport/client.rs` — `SafeDnsResolver` против DNS rebinding и `RedirectPolicy` на каждый хоп для поиска и скачивания).
- [x] **Production-гейт и ограничение доверия к прокси** (`src/config.rs`, `src/security.rs`, `docker-compose.yml` — запрет дефолтных секретов в production, `ConnectInfo<SocketAddr>` + `TWS_TRUSTED_PROXIES`).
- [x] **Пул долгоживущих `reqwest::Client`** (`src/transport/client.rs` — `ClientPool` с переиспользованием TCP/TLS-сессий и инвалидацией при смене конфига).
- [x] **Потоковый лимит загрузки и bencode-валидация `.torrent`** (`read_body_limited` + структурная проверка словаря с ключом `info`).
- [x] **Учёт `enabled` и валидация `slug`/`ID`** (`src/engine.rs`, `src/api/tws.rs` — отключённые трекеры исключены из поиска, неизвестные трекеры возвращают `400 Bad Request`).
- [x] **In-memory SHA-256 индекс API-ключей** (`src/storage.rs` — `O(1)` проверка без write-lock и без AES-расшифровки).
- [x] **Общий бюджет времени поиска и ограничение конкурентности** (`TWS_SEARCH_DEADLINE_MS`, `TWS_SEARCH_MAX_CONCURRENCY`, возврат частичных результатов с `partial: true`).

### Adaptive Transport Engine & Tracker Health
- [x] **Типизированный `AccessState` и `ResponseClassifier`** (`src/transport/classifier.rs` — `Available`, `AuthenticationRequired`, `SessionExpired`, `RateLimited`, `CaptchaRequired`, `ChallengeRequired`, `AccessDenied`, `NetworkError`, `ParseError`).
- [x] **Авто-перелогин `1×` при `SessionExpired`** и **адаптивный `Retry-After` / cooldown backoff**.
- [x] **Панель `Tracker Health` в Admin UI и API** — сводка (`Доступны / Требуют внимания / Недоступны / Отключены`), бейджи `AccessState` + HTTP-код, средняя латентность, статус сессии, подсказки действий и `POST /api/admin/trackers/{id}/reset`.

### Smart Search Engine & `openstream-release-parser`
- [x] **Workspace crate `crates/openstream-release-parser` (v2.0, WASM-ready):** нормализация названий, абсолютная нумерация серий аниме, релиз-группы, аудиокодеки и каналы, `PROPER`/`REPACK`/`REMUX`, явный `DynamicRange` (различие `SDR` vs `Unknown`), `confidence` и регрессионные тесты.
- [x] **Стабильный `releaseId` и дедупликация по `infoHash`** (`?dedupe=true`, `duplicateCount`, `altIndexers`).
- [x] **Capabilities трекеров** (`supportsImdb`, `supportsMovies`, `supportsTv`, `supportsAnime`, `encoding`, `declarative`).
- [x] **SSE Streaming Search** (`GET /api/tws/v1/search/stream`).
- [x] **Prometheus Metrics** (`GET /metrics`).

### Release Intelligence (SQLite WAL)
- [x] **Встроенный SQLite (WAL)** (`src/history.rs` → `/data/history.db`, 0 внешних контейнеров).
- [x] **Incremental Changes API** (`GET /api/tws/v1/changes?cursor=...`: `release.created`, `release.updated`, `release.episodes_added`, `release.infohash_changed`).
- [x] **Recent & RSS 2.0 API** (`GET /api/tws/v1/recent`, `GET /api/tws/v1/rss`).

### Extensibility & AI-ready Infrastructure
- [x] **OpenAPI 3.1** (`GET /api/tws/v1/openapi.json`).
- [x] **Декларативные YAML-адаптеры** (`<TWS_DATA_DIR>/trackers/*.yaml` + [docs/declarative-tracker.example.yaml](declarative-tracker.example.yaml)).
- [x] **Встроенный MCP Server** (`POST /mcp` JSON-RPC 2.0: `tws_search`, `tws_parse_title`, `tws_list_trackers`, `tws_changes`, `tws_recent`).
- [x] **Опциональный WebMCP** в Admin UI (`navigator.modelContext`).

### Production Polish & CI
- [x] **GitHub Actions CI** (`.github/workflows/ci.yml`: `clippy -D warnings`, `cargo test --workspace`, release build) и HTML-фикстуры для всех 8 адаптеров.
- [x] **Облегчённый Docker-образ** со встроенным `--healthcheck` (без `curl`).

---

## 3. Дальнейшие идеи (после `v0.3.0`)
- Сборка релизного Docker-образа на `musl` + `scratch` / `distroless` и автоматические сравнительные бенчмарки с Prowlarr / Jackett.
- Публикация `openstream-release-parser` на `crates.io` и NPM/WASM.
- Опциональная песочница WASM-адаптеров для сторонних трекер-плагинов.
