# Changelog

## 2026-12-26 · v0.2.0 · TWS Native API v1, парсер метаданных, локализация Admin UI (RU/EN) и усиление безопасности

- Изменённые и добавленные файлы: `src/parser.rs`, `src/security.rs`, `src/api/tws.rs`, `src/api/mod.rs`, `src/api/admin.rs`, `src/api/prowlarr.rs`, `src/config.rs`, `src/models.rs`, `src/storage.rs`, `src/main.rs`, `ui/index.html`, `ui/app.js`, `ui/app.css`, `.env.example`, `README.md`, `docs/ARCHITECTURE.md`, `docs/API_ARCHITECTURE.md`, `docs/CHANGELOG.md`.
- **Парсер метаданных и TWS Native API v1:** добавлены `/api/tws/v1/search`, `/api/tws/v1/trackers`, `/api/tws/v1/parse` и опциональный `?includeMetadata=true` в Prowlarr `/api/v1/search`. Каждая раздача обогащается структурированными метаданными (год, сезон, диапазон/всего серий, разрешение, источник, кодек, HDR/DV, типы и языки озвучек, студии, субтитры, флаг обновления и видео-фильтр) с серверной фильтрацией и сортировкой.
- **Безопасность:** внедрены Security Headers middleware (CSP, `X-Frame-Options: DENY`, `nosniff`, `Referrer-Policy`, `no-store` на API), строгий same-origin CORS (allowlist через `TWS_CORS_ORIGINS`), защита `/api/admin/login` от брутфорса (5 попыток / 15 мин → `429`), CSRF-токены (`X-CSRF-Token`) и `SameSite=Strict` cookies, SSRF-валидация зеркал и прокси, шифрование API-ключей в `state.json` (`AES-256-GCM`) с `scopes`, аудит-логирование и панель Security Posture.
- **Admin UI:** полная локализация RU / EN с переключателем в шапке и на экране входа (включая уровни, категории и сообщения журнала событий, а также бейджи Security Posture), панель фильтров и цветные чипы метаданных в поиске, 3 сниппета подключения (AniSync, TWS Native API, Torznab), управление правами и раскрытием API-ключей, блок Security Posture и фильтрация логов. Устранён дубль записи при очистке кэша, а при переборе зеркал сохраняется исходная причина ошибки (например, капча `torrent.by`), версия пакета поднята до `0.2.0`.
- **Миграции / обратная совместимость:** существующие plaintext API-ключи в `data/state.json` автоматически мигрируются в зашифрованный формат `enc:v1:...` с полным набором `scopes` при старте; Prowlarr и Torznab API полностью обратно совместимы.

## 2026-12-26 · v0.1.1 · Поддержка трекера `torrent.by` и per-tracker `allow_insecure_tls`

- Изменённые файлы: `src/trackers/torrentby.rs`, `src/trackers/mod.rs`, `src/models.rs`, `src/storage.rs`, `src/api/admin.rs`, `ui/index.html`, `ui/app.js`, `ui/app.css`, `README.md`, `docs/ARCHITECTURE.md`, `docs/CHANGELOG.md`.
- Добавлен адаптер публичного трекера **`torrent.by`** (`id: 8`, `slug: torrentby`, UTF-8, зеркала `https://torrent.by` и `http://torrent.by`, rate limit 12 req/min, поддержка поиска, magnet, `.torrent` и явное обнаружение антибот-страницы `/ban_free/` с понятной диагностикой в админке).
- Добавлен изолированный per-tracker параметр `allow_insecure_tls` (в `TrackerConfig`, `TrackerPublicView`, `build_http_client`, Admin API `PATCH /api/admin/trackers/{id}` и модалке настроек трекера в Admin UI) для работы с трекерами с истёкшим TLS-сертификатом (`torrent.by`) без ослабления проверки TLS для остальных трекеров.
- В Admin UI счётчик трекеров сделан динамическим, а поля логина/пароля в модалке выровнены по нижней линии (`.modal-card .grid-2 { align-items: end; }`).
- Миграции / обратная совместимость: `allow_insecure_tls` имеет `#[serde(default)]`, а `StateStore::load_or_init` автоматически дописывает `torrentby` в существующий `data/state.json`. Откат не требует миграций.

## 2026-12-26 · v0.1.0 · Первичная реализация OpenStream TWS

- Создан проект **OpenStream TWS** на Rust (`Axum`, `Tokio`, `Reqwest`, `Scraper`, `Moka`, `Governor`, `AES-256-GCM`, `rust-embed`).
- Реализованы 3 API-слоя: Prowlarr-compatible REST API (`/api/v1/system/status`, `/api/v1/search`, `/{indexerId}/download`, `/ping`), Torznab XML API (`/torznab/all/api`, `/torznab/{indexerId}/api`) и Management Admin API (`/api/admin/*`).
- Реализовано ядро `SearchEngine`: параллельный поиск, Singleflight, TTL-кэш, circuit breaker, per-tracker rate limiting, failover по зеркалам и per-tracker HTTP/SOCKS5-прокси.
- Реализованы 7 адаптеров трекеров (`RuTor`, `NoNaMe Club`, `BigFANGroup`, `Kinozal (M)`, `RuTracker.org`, `seleZen`, `RiperAM`) с поддержкой `UTF-8` и `windows-1251`, персистентных зашифрованных сессий и SSRF-защиты скачивания.
- Встроена адаптивная Admin UI (поиск с диагностикой, управление трекерами, API-ключи, сниппеты для AniSync и Torznab, системные логи) и добавлены `Dockerfile` + `docker-compose.yml`.
- По результатам локального end-to-end теста исправлены: запись `state.json` до инициализации `RwLock` (исключён `blocking_read` внутри Tokio runtime), перевод отдачи embedded UI на `.fallback(ui::fallback_asset)` (без конфликта с `/{indexer_id}/download` в Axum 0.8) и подавление шумных предупреждений `html5ever` в логах.
