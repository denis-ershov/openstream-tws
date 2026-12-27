# Roadmap OpenStream TWS

> **Текущая версия:** `v1.1.2` (Configurable Tracker Auto-Test, Zero-Drop Reliability & Gateway Hardening)  
> **Обновлено:** 2026-12-27  
> **Позиционирование:** *OpenStream TWS — Torrent Discovery & Release Intelligence Engine written in Rust.*

---

## 1. Подтверждённый ресурсный бюджет (фактические замеры `--release`)

| Метрика | Целевой бюджет | Фактический замер (`--release`) | Статус |
|---|---|---|---|
| RAM в простое | `10–25 МБ` | `~9.3 МБ` Working Set (`2.8 МБ` Private) | ✅ Выполнено |
| RAM при активном поиске (128 раздач + 100 req) | `30–80 МБ` | `~18.1 МБ` Working Set (`7.1 МБ` Private) | ✅ Выполнено |
| Ответ из кэша (p95, с парсингом и dedupe) | `≤ 10 мс` | `p50 = 2.6 мс`, `p95 = 6.7 мс` | ✅ Выполнено |
| Размер бинарника (включая SQLite, rustls, UI) | `≤ 50 МБ` | `~10.1 МБ` | ✅ Выполнено |
| Холодный запуск | `≤ 1 сек` | `~0.56 сек` | ✅ Выполнено |
| Обязательные внешние зависимости | `0` | `0` (без PostgreSQL, Redis, Node.js, Chromium) | ✅ Выполнено |

---

## 2. Все этапы Roadmap — реализованы в `v1.0.0`

- [x] **`v0.3.0` — Core Hardening, Adaptive Transport, Parser v2, SQLite WAL, SSE, OpenAPI, Prometheus, MCP:**
  - Cancellation-safe Singleflight, `ClientPool`, `SafeDnsResolver` + redirect SSRF-защита, production-гейт, `TWS_TRUSTED_PROXIES`, потоковые лимиты, SHA-256 индекс API-ключей, search deadline (`partial: true`), `AccessState` + `ResponseClassifier`, авто-перелогин `1×`, Tracker Health UI, `openstream-release-parser` v2.0 crate, дедупликация по `infoHash`, SSE Streaming Search, SQLite WAL (`/changes`, `/recent`, `/rss`), OpenAPI 3.1, Prometheus `/metrics`, MCP + WebMCP, GitHub Actions CI.
- [x] **`v0.3.1` — Stability & Hardening:**
  - Изоляция cooldown от `bypass_cache`, валидация metadata/link-local в `validate_proxy_url` + модель угроз прокси, устранение ложных срабатываний классификатора HTML (200 OK) + общий детект CAPTCHA, double-checked locking в `ClientPool`, полностью неблокирующие чтения SQLite (`spawn_blocking`) + bounded history writer (`64` батча), per-HTTP-request rate limiting, memory-weighted Moka cache (`TWS_CACHE_MAX_MB`), полная семантическая валидация `.torrent` (BEP-3 / BEP-52).
- [x] **`v0.4.0` — Advanced Transport & Sessions:**
  - Расширенная диагностика трекеров (`POST /api/admin/trackers/{id}/diagnose`: HTTP-статус, `Server`, `CF-Ray`, `AccessState`, рекомендации по каждому зеркалу).
  - Мастер импорта Cookie (`Cookie:`, DevTools `Copy as cURL`, JSON-массив cookie браузера) + очистка сессий + опциональный `external_gateway_url`.
  - Полная совместимость MCP (`2025-03-26` + `2024-11-05`, `GET /mcp` discovery, `tools`, `resources`, `prompts`).
- [x] **`v0.5.0` — Autonomous Release Monitoring (Tracker Feed Engine & Webhooks):**
  - Автономный `TrackerFeedEngine` (`TWS_FEED_INTERVAL_SECS`, ручной триггер `POST /api/admin/feed/run`, метрики `tws_feed_*`), наполняющий SQLite WAL и `/api/tws/v1/changes` без постоянных запросов клиентов.
  - Подписки и диспетчер Webhooks (`HMAC-SHA256` `X-TWS-Signature-256`, SSRF-защита, retry/backoff, фильтр по названию/типам событий, UI-управление и кнопка «Тест»).
- [x] **`v0.6.0` — Plugin Ecosystem (Declarative YAML Hot-Reload & Catalog):**
  - Горячая перезагрузка YAML-адаптеров без пересборки и перезапуска (`POST /api/admin/adapters`, `DELETE /api/admin/adapters/{slug}`, `POST /api/admin/adapters/reload`).
  - Встроенный каталог готовых шаблонов (`GET /api/admin/adapters/catalog`: TorrentPier, TBDev, Generic UTF-8) с редактором прямо в Admin UI.
- [x] **`v1.0.0` — Public Stable Release:**
  - Выделенная библиотека `src/lib.rs` и полный набор интеграционных тестов (`tests/integration_api.rs`), замороженный Native API v1, актуальная документация и подтверждённые бенчмарки.
- [x] **`v1.0.1` + `v1.1.0` — Core Reliability & Reliable Monitoring:**
  - Реальная маршрутизация через **External Gateway** (`src/transport/gateway.rs`) при `403` / anti-bot challenge / CAPTCHA с автосохранением свежих cookie в сессию трекера.
  - Разделение идентификаторов в SQLite (`listing_id`, `content_id`, `revision`, `episodes_max`), точное детектирование `release.episodes_added` (только при росте номера серии) и `release.infohash_changed` в рамках одной темы.
  - Автономный **Tracker Feed Engine** через `adapter.fetch_latest()` (без сортировки по сидерам и обрезки общим лимитом), индивидуальные `feed_interval_secs`, SQLite `feed_checkpoints` и заполнение `last_error`.
  - **SQLite Transactional Outbox** для Webhooks (`webhook_deliveries`, параллельная доставка, backoff + `dead_letter`, retention, ручной retry через Admin API и UI).
  - Исправление ключа кэша (`categories`, post-cache `limit` + автоматическая инвалидация при правках трекеров/адаптеров) и диагностика без обрезки страниц > 64 КБ (`read_body_prefix` 256 КБ + проверка поиска + живой тест External Gateway).
- [x] **`v1.1.1` — Zero-Drop Reliability, Catch-up Pagination, Gateway Hardening & `EpisodeSet`:**
  - Атомарная SQLite-транзакция для Feed Engine (`ingest_feed_batch_atomic`: `releases` + `release_events` + `webhook_deliveries` + `feed_checkpoints` в одном commit с подтверждением ACK).
  - Пагинация `fetch_latest_page()` во всех 8 встроенных и YAML адаптерах, инкрементальный catch-up до `last_top_guid` (до 3 страниц) и обнаружение разрывов (`gap_detected`).
  - Усиление External Gateway: `GatewayDnsResolver`, строгая совместимость с FlareSolverr v3 (без неподдерживаемого поля `headers`), фильтрация просроченных и чужих cookies по `domain`/`expiry`, сохранение и переиспользование `session_user_agent` (`cf_clearance` handoff).
  - Структурированный `EpisodeSet` (`{ season, from, to, total }`): точное детектирование `1-8 → 1-9`, `5-8 → 1-8`, `S01E01-12 → S02E01-02` и исключение ложных срабатываний при сужении диапазона.
  - Набор приёмочных тестов `tests/reliability_suite.rs`: реальная миграция БД `v1.0.0 → v1.1.1`, рестарт при 1000 pending webhooks, 100 одновременных Singleflight-поисков, FlareSolverr v3 UA/cookie handoff и недоступность шлюза.
- [x] **`v1.1.2` — Configurable Tracker Auto-Test:**
  - Настраиваемый планировщик `TrackerAutoTester` (`src/autotest.rs`): режимы `search` и `diagnose`, интервал `5–1440` мин, настраиваемый запрос, выбор трекеров, `autoReloginOnExpired`, `autoDisableAfterFailures`, персистентность в `state.json`, история последних 20 прогонов, API `/api/admin/autotest*`, метрики `tws_autotest_*` и панель управления в Admin UI (`/trackers`).

---

## 3. Следующие направления (`v1.2+`)
- [ ] **`v1.2.0` — Release Intelligence:** группировка версий релиза, сопоставление с AniList / TMDB / Shikimori, подписки на конкретные сериалы и аниме.
- [ ] **`v1.3.0` — Performance & Ecosystem:** сравнительные бенчмарки против Prowlarr и Jackett, клиентские SDK (TypeScript, Python, Rust), публичный каталог YAML-адаптеров.
