# OpenStream TWS

**OpenStream TWS** (*Torrent Watch Service*) — лёгкий, API-first **Torrent Discovery & Release Intelligence Engine** на Rust. Быстрая замена Prowlarr для **AniSync**, Sonarr, Radarr, qBittorrent и AI-агентов (MCP) в одном бинарнике без PostgreSQL, Redis, Node.js и встроенного браузера.

## Фактическая производительность (`--release`)

| Метрика | Результат |
|---|---|
| Размер бинарника (включая SQLite, rustls, UI) | **`~10.1 МБ`** |
| Холодный запуск | **`~0.56 сек`** |
| RAM в простое (Working Set / Private) | **`~9.3 МБ`** / `2.8 МБ` |
| RAM при активном поиске + 100 req | **`~18.1 МБ`** / `7.1 МБ` |
| Ответ из кэша (123 релиза + парсинг + dedupe) | **`p50 = 2.6 мс`**, **`p95 = 6.7 мс`** |
| Обязательные внешние сервисы | **`0`** |

[Настройка Kinozal, RuTracker, RiperAM и torrent.by](docs/TRACKER_SETUP.md)

## Перед обновлением до 1.1.7

Если используются транспортные шлюзы, до перезапуска задайте для сервиса TWS переменную `TWS_TRUSTED_GATEWAY_URLS`. Укажите точные URL доверенных внутренних сервисов через запятую, например `https://gateway:8443/v1,https://reserve:8443/v1`. Используйте односегментное имя сервиса, loopback или частный IP. Публичные адреса и многокомпонентные доменные имена исключены. Для HTTPS нужен доверенный сертификат. HTTP передаёт cookies, формы и токен открытым текстом, поэтому указывайте его только в изолированной сети.

Пустой список отключает все шлюзы, включая ранее сохранённые. Прямые запросы продолжают работать. Некорректная запись прерывает запуск. После изменения пересоздайте контейнер TWS с новым окружением, проверьте журнал запуска и диагностику трекеров. Разворачивать дополнительный сервис для работы самой политики не требуется.

## Перед обновлением до 1.1.3

1. Остановите запись и сохраните резервную копию каталога данных и действующего мастер-ключа отдельно друг от друга. При первом запуске URL прокси в `state.json` шифруются. Откат требует прежнего файла состояния.
2. Для внешних клиентов задайте `TWS_PUBLIC_URL` с адресом сервиса. При отсутствии настройки ссылки ведут на localhost. Переменная `TWS_API_KEY` действует только при создании файла состояния.
3. Проверьте права существующих ключей. Для скачивания требуется заголовок `X-Api-Key` с правом `download` либо `X-TWS-Download-Grant` с временным разрешением из результатов Prowlarr или Torznab. Клиенты, открывающие ссылку без заголовков, могут получить 401. Ссылки magnet от этого не зависят.
4. Для трекеров с реквизитами используется первое зеркало. При смене источника сначала очистите прежние реквизиты. Диагностика HTTP и проверка реального поиска выполняются отдельно.

## Возможности (`v1.1.7`)
- **OpenStream TWS Native API v1:** структурированный поиск с `openstream-release-parser` v2.0 (отдельный WASM-ready crate), раздельные `listingId` / `contentId` / `revision`, структурированный `EpisodeSet` (сезон + диапазон `from..=to`), дедупликация по `infoHash` (`?dedupe=true`), SSE Streaming Search (`/api/tws/v1/search/stream`), OpenAPI 3.1 (`/api/tws/v1/openapi.json`).
- **Настраиваемый автотест трекеров:** встроенный планировщик `TrackerAutoTester` (`search` / `diagnose`, интервал 5–1440 мин, выбор трекеров, авто-перелогин при `SessionExpired`, авто-отключение после N сбоев подряд, история прогонов, ручной запуск и метрики `tws_autotest_*`).
- **Мониторинг с восстановлением:** автономный **Tracker Feed Engine** с пагинацией catch-up (`fetch_latest_page()` 3 страницы, при повторном обходе до 12 + `gapDetected`), индивидуальными интервалами (`feed_interval_secs`) и **единой атомарной SQLite-транзакцией** (`releases` + `release_events` + `webhook_deliveries` + `feed_checkpoints`) + **Transactional Outbox Webhooks** (параллельная доставка, `HMAC-SHA256`, backoff, `dead_letter` + ручной retry).
- **Adaptive Transport & External Gateway:** `ClientPool`, `AccessState` + `ResponseClassifier`, реальная автоматическая маршрутизация через **External Gateway** (контракт FlareSolverr v3, ограниченная совместимость с Byparr для GET, `GatewayDnsResolver`, фильтрация просроченных и чужих cookies, сохранение и переиспользование `User-Agent` для `cf_clearance`), расширенная диагностика (`read_body_prefix` 256 КБ + проверка поиска + живой тест шлюза) и мастер импорта Cookie (`Cookie:`, `Copy as cURL`, JSON).
- **Plugin Ecosystem (Hot-Reload YAML):** 8 встроенных трекеров (`RuTor`, `NoNaMe Club`, `BigFANGroup`, `Kinozal (M)`, `RuTracker.org`, `seleZen`, `RiperAM`, `torrent.by`) + встроенный каталог и горячая перезагрузка пользовательских YAML-адаптеров без пересборки.
- **Клиентские API и AI:** Prowlarr REST API (`/api/v1/*`, `/{id}/download`), Torznab XML (`/torznab/*`), Prometheus (`/metrics`), полный MCP Server (`GET/POST /mcp`: `tools`, `resources`, `prompts`) и WebMCP.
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
