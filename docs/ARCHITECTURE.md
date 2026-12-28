# Архитектура OpenStream TWS

> **Версия:** `1.1.5` (Лёгкий автотест по 1 раздаче, Feed Engine по запросу, восстановление ленты и защита доступа)
> **Обновлено:** 2026-12-28

## 1. Назначение и границы
**OpenStream TWS** (*Torrent Watch Service*) — лёгкий, API-first поисковый движок и автономный сервис мониторинга релизов на Rust (`Axum 0.8` + `Tokio`), объединяющий в одном статическом бинарнике без обязательных внешних зависимостей:
- управление трекерами и адаптивный транспорт,
- структурированный парсинг метаданных (`openstream-release-parser` v2.0),
- автономный мониторинг изменений (`Tracker Feed Engine` + SQLite WAL + Webhooks),
- декларативные YAML-адаптеры с горячей перезагрузкой без пересборки,
- Prowlarr API, Torznab XML, OpenAPI 3.1, Prometheus `/metrics` и MCP / WebMCP.

Прикладная бизнес-логика (watchlist, уведомления пользователям, предпочтения) намеренно оставлена клиентам (например, **AniSync**).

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
  ├── MCP Server (GET/POST /mcp · JSON-RPC 2.0 · tools + resources + prompts)
  └── Admin API + Embedded UI (/api/admin/*, /search, /trackers, /history, /parser, /clients, /system)
        │
        ▼
  SearchEngine (Memory-Weighted Moka Cache с ключом по categories и post-cache limit · Cancellation-Safe Singleflight · Search Deadline · Semaphore · Circuit Breaker · Per-HTTP Governor RL)
  + TrackerFeedEngine (по умолчанию выключен — `TWS_FEED_INTERVAL_SECS=0`, только по запросу; при включении — инкрементальный catch-up через `adapter.fetch_latest_page()` + атомарная SQLite-транзакция с ACK)
  + TrackerAutoTester (включён по умолчанию — `TWS_AUTOTEST_ENABLED=true`; в режиме `search` вызывает `probe_tracker_search` с лимитом 1 раздача на трекер без записи в SQLite history и кэш)
  + openstream-release-parser (standalone workspace crate v2.0, WASM-ready)
        │
        ├──► Adaptive Transport Engine (src/transport/)
        │    ├── ClientPool (double-checked locking, долгоживущие reqwest::Client по трекеру)
        │    ├── ExternalGatewayClient (src/transport/gateway.rs — FlareSolverr v3/Byparr/OpenStream Gateway, GatewayDnsResolver, фильтрация expired/foreign cookies + UA handoff)
        │    ├── SafeDnsResolver + Safe RedirectPolicy (SSRF/DNS-rebinding защита)
        │    ├── Streamed body limits (read_body_limited / read_body_prefix) + семантический BEP-3/BEP-52 валидатор .torrent
        │    ├── ResponseClassifier → AccessState (401/403/429/CAPTCHA/Challenge/SessionExpired)
        │    ├── Tracker Diagnostics (256 КБ префикс + проверка поиска + живой тест External Gateway) + мастер импорта Cookie
        │    └── 1× Auto-Relogin при SessionExpired + адаптивный Retry-After backoff
        │
        ├──► Tracker Adapters (8 встроенных + hot-reload YAML-адаптеры из /data/trackers/*.yaml + встроенный каталог)
        │    (RuTor · NNMClub · BigFANGroup · Kinozal · RuTracker · seleZen · RiperAM · torrent.by)
        │
        ├──► StateStore (/data/state.json · атомарная запись · AES-256-GCM · in-memory SHA-256 индекс API-ключей · Webhooks · session_user_agent)
        ├──► ReleaseHistoryStore (/data/history.db · SQLite WAL · listing_id / content_id / revision / EpisodeSet · atomic feed_checkpoints · Transactional Outbox webhook_deliveries)
        └──► WebhookDispatcher (SQLite Transactional Outbox · параллельная доставка ≤ 8 · HMAC-SHA256 · backoff + dead_letter + retry)
```

## 3. Безопасность и модель угроз
- **API-ключи:** зашифрованы (`AES-256-GCM`), поддерживают `scopes` (`search`, `download`, `read_trackers`), проверяются за `O(1)` через in-memory SHA-256 индекс без `write`-lock и без AES-расшифровки на каждый запрос.
- **Production-гейт (`AppConfig::validate_startup`):** в production-режиме (`TWS_ENV=production` или `TWS_COOKIE_SECURE=true`) запрещён запуск со слабым паролем администратора или стандартным `TWS_MASTER_KEY`.
- **Админка, сессии и доверенные прокси:** `HttpOnly; SameSite=Strict` (`Secure` при HTTPS в TWS_PUBLIC_URL или TWS_COOKIE_SECURE=true), TTL 7 дней, brute-force защита (`5 / 15м`), обязательный `X-CSRF-Token`, проверка `ConnectInfo<SocketAddr>` против `TWS_TRUSTED_PROXIES`.
- **SSRF-защита и модель угроз прокси-режима:**
  - В прямом режиме `SafeDnsResolver` проверяет каждый резолвленный IP против loopback / RFC1918 / link-local / CGNAT / ULA; `RedirectPolicy` проверяет каждый хоп редиректа (для `download` — только хосты зеркал или `magnet:`);
  - В режиме внешнего прокси (`proxy_url` / `external_gateway_url`) DNS-резолв целевых хостов выполняется прокси-сервером — поэтому внешний прокси должен быть доверенным или иметь собственные egress-правила; при сохранении URL прокси/шлюза блокируются cloud metadata и link-local адреса (`169.254.0.0/16`, `metadata.google.internal`, `fe80::/10`), при этом поддерживаются локальные/Docker sidecar-прокси (например, Gluetun/Sing-box);
  - Webhooks проходят строгую `validate_mirror_url` + `SafeDnsResolver` + `RedirectPolicy::none()` и подписываются `HMAC-SHA256` (`X-TWS-Signature-256`).
- **Ресурсные лимиты и изоляция I/O:**
  - Moka-кэш ограничен по объёму памяти (`TWS_CACHE_MAX_MB`, по умолчанию `16 MiB`);
  - Потоковое чтение `read_body_limited` (`10 MiB` `.torrent`, `8 MiB` HTML) + BEP-3/BEP-52 валидация;
  - SQLite WAL: выделенный поток записи `tws-history-writer` (очередь `64` батча + `tws_history_dropped_batches_total`) и `spawn_blocking` на все чтения;
  - Per-HTTP-request `governor` rate limiting; `bypass_cache=true` не обходит cooldown трекера.

## 4. Архитектурное решение по плагинам и лёгкости
- Для независимого добавления и обновления трекеров без пересборки используются **декларативные YAML-адаптеры с горячей перезагрузкой (Hot-Reload)** и встроенным каталогом шаблонов. Тяжёлый WASM-рантайм (`wasmtime`/`wasmer`) намеренно **не** встроен в бинарник, чтобы сохранить размер бинарника `~10 МБ` и потребление RAM `~10–18 МБ`.
- Парсер метаданных вынесен в чистый zero-C crate `crates/openstream-release-parser`, готовый к независимой сборке и компиляции в WASM для веб-клиентов.

## 5. Состояние, доступ и обработка сбоев в 1.1.3

- StateStore изменяет копию состояния под блокировкой. После успешной замены файла публикует её в памяти и синхронизирует индекс ключей. При ошибке записи действует прежнее состояние. Это не гарантирует сохранность при аппаратном сбое диска. Пустой список ключей после отзыва сохраняется при перезапуске.
- Прокси хранится зашифрованным на диске и открывается в памяти сервера. Для доступа к секретам нужен исходный мастер-ключ. Повреждение ключа API или зашифрованного прокси останавливает запуск. Нечитаемый секрет подписанного вебхука останавливает отправку, ошибка поступает в штатный механизм повторов.
- Адрес сервиса берётся из конфигурации. Пересланные заголовки не участвуют в создании URL. В журнал HTTP попадает путь без строки запроса. Для внешнего прокси необходимо отдельно настроить исключение секретов из журналов.
- Сохранённые реквизиты ограничивают запросы первым зеркалом. Для запросов с авторизацией запрещена смена источника при перенаправлении. Администратор отдельно управляет доверием к шлюзу, который может получать cookies. Смена URL шлюза при сохранённых реквизитах разрешена только для внутренних адресов (`security::is_internal_gateway_url`: loopback/приватный IP, `localhost`, односегментное имя Docker-sidecar в общей сети, например Coolify `flaresolverr-<uuid>:8191`); для публичных FQDN реквизиты по-прежнему нужно сначала очистить. Новый URL шлюза сбрасывает предыдущий токен. Ручная cookie блокирует автоматическую замену. Явный успешный вход переключает трекер в управляемый режим. Запоздалое сохранение проверяет исходную конфигурацию и время предыдущей сессии.
- У Kinozal код HTTP проверяется до принятия сессии. Положительные признаки выбранной реализации — непустая cookie и маркер logout.php. Эти признаки и сообщения о пустой выдаче зависят от разметки сайта. Если данные есть только в промежуточном перенаправлении, подтверждение может не пройти. Неизвестная страница поиска даёт ошибку разбора.
- Поля диагностики главной страницы, поисковой HTTP-пробы и шлюза независимы. GET-проба не подтверждает работоспособность POST, авторизацию или разбор выдачи. Для проверки адаптера используется режим search. Данные ответа шлюза проверяются по формату, пользователь не получает произвольный текст внешней ошибки. Время шлюза ограничено остатком общего срока поиска. Полная совместимость Byparr с POST не предполагается.
- При отказе источника, пропуске во время паузы или истечении времени агрегат помечается partial и не кэшируется. Лимит Native API применяется после фильтрации, сортировки и дедупликации. SSE удерживает исходные результаты до события done, что увеличивает потребление памяти больших выборок.
- При разрыве ленты SQLite фиксирует полученные релизы и события, сохраняя прежние last_top_guid и last_ok_at через COALESCE. Повторный обход расширяется с 3 до 12 страниц. При исчезновении старой записи или выходе за предел глубины разрыв остаётся видимым. Автоматически гарантировать восстановление удалённых у источника данных нельзя.

### Зависимости и границы совместимости

В сборке 1.1.3 SQLite поставляется с rusqlite 0.44 и libsqlite3-sys 0.41. HTML обрабатывает scraper 0.29, YAML — yaml_serde 0.10. Обновление не меняет схему базы. Проверяется загрузка примера адаптера из docs. Для старых пользовательских YAML перед обновлением проверить разбор в тестовой копии. Остаётся риск отсутствия поддержки chrono, который используется в публичных типах дат.

## 6. Первичная настройка трекеров

Штатная настройка выполняется в разделе «Трекеры» через «Настроить». Для массового импорта при старте есть необязательный параметр TWS_TRACKER_ACCOUNTS_FILE. Приложение читает JSON до 64 КиБ после открытия StateStore, перед запуском фоновых задач. При импорте требуется собственный мастер-ключ. Допускаются только kinozal, rutracker, riperam. Каждая запись содержит непустые username и password. Для пропуска трекера не включайте его поле в файл.

Проверки для нового аккаунта включают штатный идентификатор, первое штатное HTTPS-зеркало, обязательную авторизацию, проверку сертификатов и отсутствие прокси и внешнего шлюза. Администратор отвечает за доверие к адресу сайта. Проверки не подтверждают владение доменом. При отказе импорта процесс завершается без частичного применения учётных записей. Уже имеющиеся логин, пароль или cookie препятствуют замене. При успешном импорте трекер включается, пароль шифруется, имя пользователя остаётся в состоянии. Вход произойдёт при поиске или проверке. После импорта отключите источник, иначе удалённые вручную реквизиты могут появиться вновь при рестарте.

Для torrent.by стандартный список из https://torrent.by и http://torrent.by при старте заменяется на единственный HTTPS-адрес с проверкой сертификата. Произвольные наборы зеркал не переписываются. Прямые HTTP-клиенты трекеров отклоняют понижение HTTPS до HTTP в редиректе. При ошибке сертификата проверяйте конфигурацию сайта, системное время и цепочку доверия. При 403 или CAPTCHA у источника проверяйте доступ на самом сайте. Успешный импорт не гарантирует разрешение на автоматизированные запросы.
