# Changelog

## 2026-12-30 · Обновление README (EN/RU) к релизу v1.1.19

- Изменённые файлы: `README.md`, `README.ru.md`, `docs/CHANGELOG.md`.
- Актуализированы `README.md` и `README.ru.md` под `v1.1.19`: описаны сериализация входа по трекеру, seed `cf_clearance` + `User-Agent` через доверенные внутренние шлюзы (Byparr / FlareSolverr), прямой GET-повтор после cookie-less шлюза, расширенный бюджет дедлайна (≥120с) для шлюзных трекеров и классификация CAPTCHA/challenge.
- Документация по архитектуре не обновлялась: правки касаются только публичных README, архитектура уже актуализирована в `v1.1.19`.

## 2026-12-29 · v1.1.19 · Детекция CAPTCHA на RuTracker и прямой повтор GET с `cf_clearance` после cookie-less шлюза

- Изменённые файлы: `Cargo.toml`, `Cargo.lock`, `src/transport/classifier.rs`, `src/trackers/mod.rs`, `docs/ARCHITECTURE.md`, `docs/CHANGELOG.md`.
- **Точная диагностика CAPTCHA на RuTracker (`src/transport/classifier.rs`):** страница входа RuTracker с `cap_sid` теперь классифицируется как `AccessState::CaptchaRequired` (с рекомендацией импортировать `bb_session` из браузера), а не маскируется под `SessionExpired` из-за наличия поля `login_username`.
- **Поддержка cookie-less шлюзов (Byparr) для трекеров с ручной/сохранённой сессией (`src/trackers/mod.rs`):** Byparr не принимает входящие cookies (`bb_session`/`uid`), поэтому при fallback-запросе на `tracker.php` возвращает страницу логина, но при этом отдаёт валидные `cf_clearance` и `userAgent`. В `checked_fallback` добавлен 1 прямой GET-повтор с `merge_cookie_headers(auth.cookie, cf_clearance)` и UA браузера шлюза: при успехе возвращается реальная выдача, а `cf_clearance` + UA сохраняются для последующих прямых запросов без шлюза.
- **Совместимость и откат:** схема данных и HTTP API не меняются. Откат — образ `v1.1.18`.

## 2026-12-29 · v1.1.18 · Исправление пустой выдачи Kinozal, seed RuTracker через `/forum/login.php` и сериализация логина

- Изменённые файлы: `Cargo.toml`, `Cargo.lock`, `src/trackers/kinozal.rs`, `src/engine.rs`, `docs/ARCHITECTURE.md`, `docs/CHANGELOG.md`.
- **Kinozal — распознавание пустой выдачи (`src/trackers/kinozal.rs`):** реальная страница пустых результатов на `kinozal.me` содержит текст «Найдено 0 раздач / Нет активных раздач, приносим извинения. Пожалуйста, уточните параметры поиска», который раньше не совпадал с маркерами и ошибочно возвращал `ParseError` (`Kinozal вернул неизвестную разметку`). Добавлены маркеры `"найдено 0 раздач"`, `"нет активных раздач"`, `"уточните параметры поиска"` и регрессионный unit-тест.
- **RuTracker — seed `cf_clearance` через `/forum/login.php` (`src/engine.rs`):** на проде подтверждено, что `cf_clearance`, полученный через корень `https://rutracker.org`, отклоняется Cloudflare при прямом POST на `/forum/login.php` (`HTTP 403`), тогда как seed через `<mirror>/forum/login.php` проходит прямой POST логина (`HTTP 200`). `seed_gateway_clearance` теперь использует `/forum/login.php` для RuTracker (аналогично `/browse.php` для Kinozal).
- **Сериализация логина и сохранение сессии (`src/engine.rs`):**
  - Добавлен per-tracker `Mutex` (`login_locks`) вокруг `login_once_inner` с перепроверкой свежей сессии из `StateStore` после захвата лока: при батч-сканах в External Gateway (Byparr) уходит только один браузерный запрос на трекер, а параллельные запросы подхватывают сохранённую сессию+UA вместо шторма в Byparr.
  - В ручном перелогине `relogin_tracker` теперь сохраняется `auth.user_agent.as_deref()` (ранее передавалось `None`).
  - При обновлении cookies через gateway fallback (`search_single_tracker`, `poll_tracker_latest_catchup`) новые cookies сливаются с текущими через `merge_cookie_headers`, а `build_auth_context` подмешивает `cf_clearance` из `session_cookie_enc` к ручной cookie, если в ней его нет.
- **Совместимость и откат:** схема данных и HTTP API не меняются. Откат — образ `v1.1.17`.

## 2026-12-29 · Проектный AGENTS.md для AI-агентов

- Изменённые файлы: `AGENTS.md`, `docs/CHANGELOG.md`.
- Добавлен корневой `AGENTS.md` с проектными инструкциями для AI-агентов: назначение OpenStream TWS, сетевой подсистемы (сессии, классификация ответов, обработка challenge/CAPTCHA, rate-limit, диагностика), принципы работы с защитными механизмами сайтов, quality gates (`cargo fmt`, `cargo clippy`, `cargo test`) и гейт документации. Текст синхронизирован с центральным набором правил `ai-agent-rules/projects/openstream-tws.md`. Поведение приложения не меняется; откат — удалить `AGENTS.md` и эту запись.
- Документация по архитектуре не обновлялась: изменение затрагивает только инструкции для AI-агентов, а не компоненты, API или поток данных системы.

## 2026-12-29 · v1.1.17 · Отдельный no-redirect клиент для логинов Kinozal/RuTracker

- Изменённые файлы: `Cargo.toml`, `Cargo.lock`, `src/trackers/mod.rs`, `src/trackers/kinozal.rs`, `src/trackers/rutracker.rs`, `docs/CHANGELOG.md`.
- Коммит v1.1.16 не собирался: в reqwest 0.12 нет per-request `RequestBuilder::redirect` (политика задаётся только на `ClientBuilder`, отдельной фичи `redirect` не существует). Вместо неё логины Kinozal/RuTracker используют общий `no_redirect_client()` (`Policy::none`, timeout 30с) из `trackers/mod.rs`; зависимости и фичи reqwest не меняются. Откат — образ v1.1.15.

## 2026-12-29 · v1.1.16 · Логины Kinozal/RuTracker принимают redirect с сессионной cookie

- Изменённые файлы: `Cargo.toml`, `Cargo.lock`, `src/trackers/kinozal.rs`, `src/trackers/rutracker.rs`, `src/trackers/mod.rs`, `docs/CHANGELOG.md`.
- **Причина (проверено на проде):** успешный вход Kinozal отвечает `302` на `userdetails.php` с сессионными cookie `uid`+`pass` в `Set-Cookie`. Клиент следовал редиректу, финальные заголовки cookie не содержали, а страница после редиректа не содержала маркер `logout.php` — вход ошибочно считался неподтверждённым, хотя seed-clearance уже проходил.
- **Исправление:** логины Kinozal и RuTracker больше не выполняют редиректы (`Policy::none`); `302` с сессионной cookie в `Set-Cookie` считается успешным входом (`checked_login` для Kinozal требует непустые `uid`+`pass`, общий `checked_login_response` возвращает cookie из redirect-ответа). Остальные адаптеры, использующие `checked_login_response` с обычным следованием редиректам, не затронуты.
- **Совместимость и откат:** схема данных не меняется. Откат — образ v1.1.15.

## 2026-12-29 · v1.1.15 · Seed Kinozal только через browse.php

- Изменённые файлы: `Cargo.toml`, `Cargo.lock`, `src/engine.rs`, `docs/CHANGELOG.md`.
- **Причина:** prod-замер показал, что Byparr на Kinozal теперь решает challenge за 55–76 секунд за страницу; проход seed по двум кандидатам (главная + browse.php) не укладывался даже в 120-секундный бюджет поиска.
- **Исправление:** для Kinozal единственный кандидат seed — `<mirror>/browse.php` (clearance оттуда подтверждённо проходит прямой логин на проде); для прочих трекеров кандидат прежний — базовое зеркало. После seed-логина поиск идёт напрямую с clearance+UA, без повторного браузерного визита.
- **Совместимость и откат:** схема данных не меняется. Откат — образ v1.1.14.

## 2026-12-29 · v1.1.14 · Бюджет шлюзных трекеров 120с и сохранение UA после seed-логина

- Изменённые файлы: `Cargo.toml`, `Cargo.lock`, `src/engine.rs`, `docs/CHANGELOG.md`.
- **Причина:** seed Kinozal через browse.php занимает 20–61с (проверено на проде), и цепочка «seed → логин → поиск» не укладывалась в 60с даже после v1.1.12: поиск обрывался внешним дедлайном до завершения seed.
- **Исправление:** эффективный дедлайн трекеров с настроенным шлюзом — не менее 120 секунд; бюджет каждой seed-попытки — 90 секунд (верхняя граница `send_via_gateway`). Для трекеров без шлюза дедлайн прежний (15с).
- **Сохранение сессии после seed-логина:** UA браузера шлюза теперь пишется в `session_user_agent` при сохранении сессии после логина (поиск и лента), а seeded-cookie без сессии больше не записывается в refreshed-cookie auth-контекста — иначе success-ветка поиска могла перезатереть полноценную сессию одним лишь clearance.
- **Совместимость и откат:** схема данных не меняется; первый поиск шлюзного трекера может занимать до ~2 минут, последующие — по сохранённой сессии. Откат — образ v1.1.13.

## 2026-12-29 · v1.1.13 · Seed-clearance для Kinozal через browse.php и сохранение clearance в сессии

- Изменённые файлы: `Cargo.toml`, `Cargo.lock`, `src/engine.rs`, `docs/CHANGELOG.md`.
- **Seed по двум кандидатам:** главная страница Kinozal clearance не выдаёт (cookie появляется только на challenged `browse.php`, проверено на проде через Byparr). `seed_gateway_clearance` теперь пробует базовый URL зеркала, затем `<mirror>/browse.php`, и берёт первый ответ с `cf_clearance`.
- **Clearance сохраняется в возвращаемой сессии:** после успешного seed-повтора логина пара `cf_clearance` подмешивается (`merge_cookie_headers`) в cookie, которую `login_once` возвращает вызывающему коду, — иначе сессия сохранялась без clearance, и следующий прямой запрос снова упирался в CF. Для RuTracker перенос clearance в прямой клиент по-прежнему не проходит fingerprint-проверку Cloudflare (проверено на проде) — там нужен импорт сессии вручную; для Kinozal прямой логин с browse-clearance проходит (200 на проде).
- **Совместимость и откат:** схема данных не меняется. Откат — образ v1.1.12.

## 2026-12-29 · v1.1.12 · Внешний дедлайн параллельного поиска учитывает трекеры со шлюзом

- Изменённые файлы: `Cargo.toml`, `Cargo.lock`, `src/engine.rs`, `docs/CHANGELOG.md`.
- **Причина:** v1.1.11 поднял дедлайн внутри `search_single_tracker`, но внешний `deadline_sleep` в `execute_parallel_search` и стримовом поиске по-прежнему обрывал все ожидающие трекеры по глобальному лимиту (15с) — Kinozal умирал с `Search deadline exceeded (15000ms)` до завершения seed/gateway.
- **Исправление:** общий дедлайн обоих путей поиска теперь максимум из эффективных дедлайнов выбранных трекеров (`effective_tracker_deadline`: для трекера с настроенным шлюзом — не меньше его `timeout_secs`). Диагностическое сообщение о дедлайне использует тот же общий бюджет.
- **Совместимость и откат:** для трекеров без шлюза поведение прежнее; схема данных не меняется. Откат — образ v1.1.11.

## 2026-12-29 · v1.1.11 · RuTracker через GET-шлюз и дедлайн поиска для трекеров со шлюзом

- Изменённые файлы: `Cargo.toml`, `Cargo.lock`, `src/engine.rs`, `src/trackers/rutracker.rs`, `docs/ARCHITECTURE.md`, `docs/CHANGELOG.md`.
- **RuTracker: поиск и лента переведены с POST на GET** (`tracker.php?nm=...&o=10&s=2`, лента `?nm=&o=1&s=2&start=...`): HTML для парсера тот же, но запрос теперь проходит через GET-only External Gateway (Byparr) с импортированной сессией — браузер шлюза решает challenge и отдаёт выдачу. POST к RuTracker через Byparr невозможен (в его API только GET), а FlareSolverr с серверного IP challenge не решает (таймаут 120с на проде).
- **Дедлайн поиска для трекеров со шлюзом:** если у трекера настроен доверенный шлюз, общий бюджет поиска — максимум из глобального дедлайна и `timeout_secs` трекера (на проде 60с для Kinozal/RuTracker): браузерное решение challenge занимает 20–60с и не укладывалось в 15с.
- **Прод (itdns.ru):** в `TWS_TRUSTED_GATEWAY_URLS` добавлены обе записи — Byparr и FlareSolverr (Coolify service). Шлюз прописан только Kinozal/RuTracker (timeout 60); у torrent.by шлюз снят (Byparr: `SEC_ERROR_UNKNOWN_ISSUER`, `/ban_free/` — капча по IP).
- **Совместимость и откат:** схема данных не меняется; GET-поиск RuTracker работает и напрямую при валидной сессии. Откат — образ v1.1.10.

## 2026-12-29 · v1.1.10 · Seed `cf_clearance` через шлюз перед логином трекеров с реквизитами

- Изменённые файлы: `Cargo.toml`, `Cargo.lock`, `src/engine.rs`, `src/trackers/mod.rs`, `src/trackers/kinozal.rs`, `src/trackers/rutracker.rs`, `docs/ARCHITECTURE.md`, `docs/CHANGELOG.md`.
- **Причина:** логины Kinozal/RuTracker шли напрямую без шлюза и падали на `cf-mitigated: challenge` за ~90 мс ещё до поиска; при этом `session=False` у обоих — поиск не начинался вовсе. Шлюз был подключён только к поисковому транспорту, логин его не использовал.
- **Seed + повтор логина (`SearchEngine::login_once`):** при challenge/captcha/access-denied на прямом входе и настроенном доверенном шлюзе TWS один раз делает GET базового зеркала через шлюз, забирает `cf_clearance` и UA браузера шлюза, подмешивает их в auth-контекст (`merge_cookie_headers`) и повторяет прямой логин. Seed сознательно вне общего поискового дедлайна (бюджет — `timeout_secs` трекера): решение challenge браузером занимает ~20с при лимите поиска 15с. Повторный вход пароля при challenge на самой защитной проверке не делается — только этот один seed-повтор после предварительно неудачной попытки без clearance.
- **Логины Kinozal/RuTracker:** вместо полного удаления Cookie теперь отправляется только пара `cf_clearance` из seeded-контекста (`clearance_cookie_pair`); старая сессионная cookie по-прежнему не подтверждает вход по паролю.
- **Прод (itdns.ru):** Byparr решает challenge Kinozal/RuTracker за ~20с там, где FlareSolverr с этого IP таймаутится; шлюз `http://byparr-tws:8191/v1` уже в `TWS_TRUSTED_GATEWAY_URLS`. У torrent.by шлюз снят: Byparr получает `SEC_ERROR_UNKNOWN_ISSUER` на самом сайте (502), а `/ban_free/` — капча по текущему IP, шлюзом с того же IP не обходится.
- **Совместимость и откат:** схема данных не меняется; seed срабатывает только для доверенных шлюзов из `GatewayPolicy`. Откат — образ v1.1.9.

## 2026-12-29 · v1.1.9 · Публичное оформление репозитория (Open-Source Community Pack)

- Добавлены и обновлены: `README.md` (English), `README.ru.md` (Русский), `LICENSE` (MIT), `SECURITY.md`, `CONTRIBUTING.md`, `.github/ISSUE_TEMPLATE/{bug_report,feature_request}.yml`, `.github/PULL_REQUEST_TEMPLATE.md`, `.github/dependabot.yml`, `.gitignore`, `docs/CHANGELOG.md`.
- Проведён аудит безопасности перед открытием репозитория; убрано упоминание внутреннего имени хоста из текста changelog, добавлен `.freebuff` в `.gitignore`.

## 2026-12-29 · v1.1.9 · Пропуск не-IMDb трекеров на `imdbId`-only запросах, быстрый возврат при локальном rate-limit и кириллические метки озвучек RuTor

- Изменённые файлы: `Cargo.toml`, `Cargo.lock`, `crates/openstream-release-parser/src/lib.rs`, `src/engine.rs`, `src/storage.rs`, `docs/ARCHITECTURE.md`, `docs/CHANGELOG.md`.
- **Пропуск трекеров без поддержки IMDb при `imdbId`-only поиске (`src/engine.rs`):**
  - Если приходит запрос с пустым `q` и непустым `imdbId`, трекеры с `capabilities.supports_imdb == false` (`nnmclub`, `bigfangroup`, `kinozal`, `rutracker`, `riperam`, `torrentby`) сразу пропускаются (`skipped: true, ok: true, failure_stage: "unsupported_imdb"`) до `acquire_rate_limit` и HTTP-запросов. Это устраняет выжигание лимитов и 80+ случайных раздач с главной страницы во время батч-сканов AniSync.
- **Стабильность при батч-сканах и rate limiting (`src/engine.rs`, `src/storage.rs`):**
  - В `search_once` ожидание локального `governor` rate limiter ограничено `min(remaining, 4s)`: при перегрузке локального лимита трекер быстро возвращает `AccessState::RateLimited` (`retry_after = 5s`) вместо 15-секундного зависания всего запроса (`Истёк общий срок поиска`).
  - В `default_trackers()` повышен дефолтный `rate_limit_per_min` до `45` для `rutor`, `nnmclub` и `bigfangroup`.
- **Парсер метаданных (`crates/openstream-release-parser/src/lib.rs`):**
  - Добавлена поддержка кириллических трекерных меток озвучек RuTor (`| Д |`, `| Р |`, `| Л |`, `| А |`) и латинских (`| P |`, `| L |`, `| A |`) для `audio_types` и `audio_languages: ["ru"]`, а также студии `Смотри Кино`.
- **Совместимость и откат:** схема SQLite и `state.json` не меняются; откат — возврат образа `v1.1.8`.

## 2026-12-28 · v1.1.8 · Паузы при недоступности трекеров и диагностика настроек

- Поиск соблюдает оставшееся время после входа и ожидания лимита. После HTTP 503 TWS учитывает Retry-After и приостанавливает следующие попытки. Диагностический автотест пропускает активную паузу без увеличения счётчика ошибок.
- На карточке видны ограничения шлюза и общий срок поиска, если он меньше таймаута запроса. Для журнала ошибок поиска добавлен этап сбоя. Ранее сохранённые адреса не получают доверия автоматически.
- Изменены `Cargo.toml`, `Cargo.lock`, `src/api/admin.rs`, `src/autotest.rs`, `src/engine.rs`, `src/models.rs`, `src/trackers/mod.rs`, `src/transport/classifier.rs`, `src/transport/diagnose.rs`, `tests/integration_api.rs`, `ui/app.js`, `docs/API_ARCHITECTURE.md`, `docs/ARCHITECTURE.md`, `docs/CHANGELOG.md`.
- Схема хранения и окружение не меняются. Новые поля HTTP API добавлены без удаления прежних. Откат — вернуть образ v1.1.7 с тем же томом данных и окружением.

## 2026-12-28 · v1.1.7 · Явное доверие к внутренним шлюзам

- Исправлен незавершённый вход в рабочей копии. Поиск, лента и ручной вход используют общую проверку сессии. RuTracker требует непустую `bb_session`. При входе по паролю Kinozal и RuTracker не отправляют прежнюю cookie. Удалён неиспользуемый экспериментальный повтор входа после защитной проверки.
- Диагностика различает этап сбоя, попытку обращения к шлюзу, успешный ответ и длительность. Добавлены русские и английские подписи в админке. Лента сохраняет причину ошибки повторной авторизации. Дополнительно изменены `src/autotest.rs`, `src/models.rs`, `src/trackers/kinozal.rs`, `src/trackers/rutracker.rs` и `ui/app.js`.
- Оператор задаёт точные URL в `TWS_TRUSTED_GATEWAY_URLS`. Сохранение и отправка проверяют один список. Подключение отклоняет смешанные DNS-ответы и не использует системные прокси. Смена адреса сохраняет реквизиты трекера, предыдущий токен удаляется.
- Несовместимое изменение. По умолчанию шлюзы заблокированы, публичные адреса и FQDN исключены. Перед обновлением задайте список внутренних адресов и перезапустите TWS. Пользователям Rust-функции `send_via_gateway` нужно передать первым аргументом ссылку на `GatewayPolicy`.
- Миграция данных не нужна. Для отката сначала отключите недоверенные сохранённые шлюзы, затем верните образ и конфигурацию 1.1.6. Предыдущая версия не проверяет список.
- Изменены `Cargo.toml`, `Cargo.lock`, `.env.example`, `docker-compose.yml`, `README.md`, `src/main.rs`, `src/security.rs`, `src/storage.rs`, `src/engine.rs`, `src/api/admin.rs`, `src/trackers/mod.rs`, `src/transport/gateway.rs`, `src/transport/diagnose.rs`, `tests/integration_api.rs`, `tests/reliability_suite.rs`, `docs/ARCHITECTURE.md`, `docs/API_ARCHITECTURE.md`, `docs/CHANGELOG.md`.

## 2026-12-28 · v1.1.6 · Внутренний External Gateway для трекеров с реквизитами

- Изменённые файлы: `Cargo.toml`, `Cargo.lock`, `src/security.rs`, `src/api/admin.rs`, `docs/ARCHITECTURE.md`, `docs/CHANGELOG.md`.
- **Смена шлюза при реквизитах — только для внутренних адресов:** `PATCH /api/admin/trackers/{id}` раньше запрещал смену `external_gateway_url`, если у трекера сохранены логин/пароль/cookie («Сначала очистите реквизиты трекера перед сменой шлюза»). Теперь смена разрешена без очистки реквизитов, когда новый шлюз — внутренний (`security::is_internal_gateway_url`): loopback/приватный IP, `localhost` или односегментное имя Docker-sidecar (например, `flaresolverr-<uuid>:8191` в общей сети Coolify). Для публичных FQDN ограничение сохранено, текст ошибки уточнён — сессионные cookie не должны уходить на внешний шлюз.
- **Эксплуатация на проде (production / Coolify):** отдельный FlareSolverr-service уже установлен; шлюз прописан только трекерам, которым он нужен для обхода `cf-mitigated: challenge` (Kinozal, RuTracker). Трекеры без необходимости логина работают напрямую, шлюз им не ставится.
- **Совместимость и откат:** схема данных и API-контракт не меняются; для публичных шлюзов поведение прежнее. Откат — вернуть `ensure!` в `src/api/admin.rs` к запрету при наличии реквизитов и/или удалить `external_gateway_url` у трекера.

## 2026-12-28 · v1.1.5 · Лёгкий автотест (максимум 1 раздача на трекер без выкачивания истории) + Feed Engine только по запросу

- Изменённые файлы: `Cargo.toml`, `Cargo.lock`, `src/config.rs`, `src/models.rs`, `src/engine.rs`, `src/autotest.rs`, `.env.example`, `docker-compose.yml`, `docs/ARCHITECTURE.md`, `docs/CHANGELOG.md`.
- **Лёгкий автотест (`SearchEngine::probe_tracker_search`):**
  - Автотест (`TWS_AUTOTEST_ENABLED=true` по умолчанию) переведён на выделенный метод `probe_tracker_search`: берёт максимум **1 раздачу** (`limit = 1`) с каждого трекера как подтверждение работоспособности и **не** записывает массовые результаты в SQLite `history.db` и поисковый кэш.
- **Feed Engine остаётся выключенным по умолчанию (`TWS_FEED_INTERVAL_SECS=0`):** фоновое скачивание лент раздач отключено — раздачи запрашиваются только по запросу клиентов или по ручной кнопке «Опросить сейчас».

## 2026-12-28 · v1.1.4 · Режим строго «по запросу» (отключение фонового опроса трекеров по умолчанию)

- Изменённые файлы: `Cargo.toml`, `Cargo.lock`, `src/config.rs`, `src/models.rs`, `.env.example`, `docker-compose.yml`, `docs/ARCHITECTURE.md`, `docs/CHANGELOG.md`.
- **Отключён фоновый опрос трекеров по умолчанию:**
  - `TWS_FEED_INTERVAL_SECS` по умолчанию установлен в `0` (было `900`), поэтому `TrackerFeedEngine` больше не скачивает ленты раздач сам по расписанию — опрос выполняется только вручную (`POST /api/admin/feed/run`) или при явном задании `TWS_FEED_INTERVAL_SECS >= 60`.
  - `TWS_AUTOTEST_ENABLED` и `AutoTestConfig::default().enabled` по умолчанию установлены в `false` (было `true`), поэтому фоновый автотест не делает самостоятельных запросов к трекерам — проверки запускаются только вручную или при явном включении в Admin UI (`/trackers`).
- **Совместимость и откат:** схема SQLite и `state.json` не меняются; для возврата фонового опроса достаточно задать `TWS_FEED_INTERVAL_SECS=900` и/или включить автотест в админке.

## 2026-12-27 · 1.1.3 · Первичная настройка трекеров

- Изменены `src/main.rs`, `src/storage.rs`, `src/transport/client.rs`, `ui/app.js`, `tests/integration_api.rs`, `.env.example`, `README.md`, `docs/ARCHITECTURE.md`, `docs/CHANGELOG.md`. Добавлены `docker-compose.trackers.yml` и `docs/TRACKER_SETUP.md`.
- Необязательный импорт из файлового секрета заполняет и включает только ещё не настроенные аккаунты Kinozal, RuTracker и RiperAM. Обновлены подсказки для HTTP 403 и CAPTCHA. Контракт HTTP API не изменился.
- Миграция штатной пары зеркал torrent.by оставляет только HTTPS и включает проверку сертификата. Прямые редиректы с HTTPS на HTTP запрещены. Сайты с неисправным TLS могут стать недоступны.
- Откат предполагает отключение файлового секрета и восстановление прежней конфигурации из копии. Схема базы не изменяется.

## 2026-12-27 · v1.1.3 · Права доступа, диагностика трекеров и восстановление ленты

- Исправлены проверки прав Torznab и MCP, валидация списка прав, отзыв ключей и публикация изменений только после успешной записи. Секреты прокси шифруются, при повреждении секрета подписанный вебхук не отправляется.
- Ключи исключены из генерируемых ссылок. Скачивание требует заголовка с ключом или временным разрешением для отдельной цели. Задать TWS_PUBLIC_URL для внешних клиентов. Клиенты, не передающие заголовки при загрузке, могут получить 401. TWS_API_KEY применяется только при первичной инициализации.
- Для учётных данных используется только первое зеркало. Отделены ручной и управляемый режимы сессии. Исправлена обработка HTTP-ошибок входа, нераспознанных страниц Kinozal, ответов шлюза и пропусков автотеста. Работоспособность конкретного внешнего сайта не гарантируется.
- Ошибки источников исключают кэширование неполной выдачи. Глобальные фильтры применяются до ограничения выдачи, итог SSE передаётся в done.releases. При разрыве ленты старая контрольная точка остаётся доступной для повторного обхода.
- Обновлены rusqlite до 0.44 и scraper до 0.29. Удалён неиспользуемый quick-xml. Сериализация YAML переведена на yaml_serde. Проведено форматирование рабочей области Rust.
- Миграция при запуске шифрует proxy_url в state.json. Схема SQLite не меняется. Перед развёртыванием остановить запись, сохранить каталог данных и отдельно мастер-ключ. Для отката остановить сервис, сохранить новое состояние, вернуть совместимую копию state.json, исходный мастер-ключ и прежний бинарник. Сверить изменения настроек и отзывы ключей после резервной копии до открытия доступа. Новую историю SQLite не заменять старой без сверки.
- Проверены 74 теста, Clippy с запретом предупреждений, rustfmt, синтаксис JS, Windows release и запуск на loopback с временным состоянием. Cargo Audit не нашёл известных уязвимостей, остаётся уведомление об отсутствии сопровождения chrono.
- Изменены `.env.example`, `Cargo.toml`, `Cargo.lock`, `README.md`, `ui/app.js`, `src/{autotest,config,engine,feed,models,security,storage,webhooks}.rs`, `src/api/{admin,mcp,mod,openapi,prowlarr,torznab,tws}.rs`, `src/trackers/{declarative,kinozal,mod,riperam,rutracker,selezen}.rs`, `src/transport/{classifier,client,diagnose,gateway}.rs`, `tests/{integration_api,reliability_suite}.rs`, `docs/{ARCHITECTURE,API_ARCHITECTURE,CHANGELOG}.md`. Добавлен `docs/AUDIT_2026-12-27.md`.
- Только форматирование в `crates/openstream-release-parser/src/lib.rs`, `src/{crypto,history,main}.rs`, `src/api/{metrics,ui}.rs`, `src/trackers/{bigfangroup,nnmclub,rutor,torrentby}.rs` и `src/transport/mod.rs`.

## 2026-12-27 · v1.1.2 · Настраиваемый автотест трекеров (`TrackerAutoTester`)

- Изменённые и добавленные файлы: `Cargo.toml`, `Cargo.lock`, `src/autotest.rs`, `src/lib.rs`, `src/models.rs`, `src/config.rs`, `src/storage.rs`, `src/main.rs`, `src/api/mod.rs`, `src/api/admin.rs`, `src/api/metrics.rs`, `ui/index.html`, `ui/app.css`, `ui/app.js`, `.env.example`, `docker-compose.yml`, `tests/integration_api.rs`, `README.md`, `docs/ARCHITECTURE.md`, `docs/API_ARCHITECTURE.md`, `docs/ROADMAP.md`, `docs/CHANGELOG.md`.
- **Движок `TrackerAutoTester` (`src/autotest.rs`):**
  - Фоновый планировщик с динамическим перепланированием (через `tokio::sync::Notify` — изменения вступают в силу мгновенно без перезапуска контейнера) и сохранением конфигурации `AutoTestConfig` в `state.json` (дефолты через `TWS_AUTOTEST_ENABLED`, `TWS_AUTOTEST_INTERVAL_MINS`, `TWS_AUTOTEST_QUERY`).
  - Настраиваемые параметры: включение/выключение, интервал (`5–1440` мин), режим (`search` — тестовый поиск или `diagnose` — проверка зеркал + поиска + External Gateway), тестовый запрос, включение выключенных трекеров, белый список трекеров, авто-перелогин при `SessionExpired` и опциональное авто-отключение трекера после N последовательных провалов (`0` = выкл).
  - Кольцевой буфер истории последних 20 прогонов (`AutoTestRunSummary`) и детализация по каждому трекеру (`AutoTestTrackerResult`).
- **API, метрики и Admin UI:**
  - Новые эндпоинты: `GET /api/admin/autotest`, `PATCH /api/admin/autotest`, `POST /api/admin/autotest/run` + поле `autoTest` в `GET /api/admin/overview`.
  - Prometheus-метрики: `tws_autotest_enabled`, `tws_autotest_runs_total`, `tws_autotest_last_passed`, `tws_autotest_last_failed`.
  - В Admin UI на вкладке `/trackers` добавлена адаптивная карточка «Автотест трекеров» (RU/EN, строгий CSP без inline-стилей) с кнопкой «Проверить все сейчас», сворачиваемой формой настроек, чипами результатов и историей прогонов.

## 2026-12-26 · v1.1.1 · Zero-Drop Feed ACK, Catch-up Pagination, Gateway Hardening (FlareSolverr v3 + UA/Cookie Handoff), `EpisodeSet` & Reliability Suite

- Изменённые и добавленные файлы: `Cargo.toml`, `Cargo.lock`, `src/models.rs`, `src/storage.rs`, `src/transport/gateway.rs`, `src/trackers/mod.rs`, `src/trackers/*.rs`, `src/history.rs`, `src/engine.rs`, `src/feed.rs`, `src/main.rs`, `src/api/admin.rs`, `tests/integration_api.rs`, `tests/reliability_suite.rs`, `README.md`, `docs/ARCHITECTURE.md`, `docs/API_ARCHITECTURE.md`, `docs/ROADMAP.md`, `docs/CHANGELOG.md`.
- **P0 · Атомарный Feed Commit (Zero-Drop ACK) (`src/history.rs`, `src/feed.rs`):**
  - Добавлена единая SQLite-транзакция `ingest_feed_batch_atomic`: `releases`, `release_events`, `webhook_deliveries` и `feed_checkpoints` фиксируются атомарно в одном commit; `webhooks.wake()` вызывается только после подтверждённой записи, исключая потерю событий Feed Engine при переполнении очереди поиска.
- **P1 · Инкрементальный Catch-up и Gap Detection (`src/trackers/*.rs`, `src/engine.rs`, `src/feed.rs`):**
  - Добавлен метод `TrackerAdapter::fetch_latest_page(..., page, limit)` с пагинацией для всех 8 встроенных адаптеров и плейсхолдером `{page}` для YAML-адаптеров.
  - `poll_tracker_latest_catchup` дочитывает до 3 страниц до совпадения с `last_top_guid` (сравнение по нормализованному пути без привязки к зеркалу) и фиксирует `pages_scanned` и `gap_detected` в `feed_checkpoints`.
- **P1 · Усиление External Gateway (`src/transport/gateway.rs`, `src/storage.rs`, `src/trackers/mod.rs`):**
  - Добавлен `GatewayDnsResolver` (разрешает Docker/loopback sidecar-шлюзы, блокирует cloud metadata и link-local IP на уровне DNS).
  - Payload приведён к строгому контракту FlareSolverr v3 / Byparr / OpenStream Gateway (без неподдерживаемого в FlareSolverr v3 поля `headers`).
  - Реализована фильтрация просроченных cookies (`expiry`/`expires`) и доменная изоляция (`domain` сверяется с хостом трекера), а также сохранение и переиспользование `session_user_agent` (`solution.userAgent` от шлюза используется в `auth_headers()`, что необходимо для работы `cf_clearance`).
- **P2 · Структурированный `EpisodeSet` (`src/history.rs`):**
  - В SQLite добавлена колонка `episodes_json` (`{ season, from, to, total }`): корректно фиксирует `release.episodes_added` при расширении вниз (`5-8 → 1-8`), росте вверх (`1-8 → 1-9`, `1-8 → 2-9`) и начале нового сезона (`S01E01-12 → S02E01-02`), и `release.updated` при сужении диапазона.
- **P1 · Приёмочный набор `tests/reliability_suite.rs`:**
  - Реальная миграция схемы SQLite `v1.0.0 → v1.1.1` (старые `btih:` записи, дубликаты между трекерами, смена зеркала до миграции), рестарт при 1000 pending webhooks, 100 одновременных Singleflight-поисков, атомарный Feed ACK, FlareSolverr v3 UA/cookie handoff и недоступность шлюза.

## 2026-12-26 · v1.1.0 · Core Reliability & Reliable Monitoring (External Gateway, Listing/Content IDs, Feed `fetch_latest()`, SQLite Webhook Outbox, Cache & Diagnostics Fixes)

- Изменённые и добавленные файлы: `Cargo.toml`, `src/security.rs`, `src/models.rs`, `src/storage.rs`, `src/transport/gateway.rs`, `src/transport/client.rs`, `src/transport/diagnose.rs`, `src/transport/mod.rs`, `src/trackers/mod.rs`, `src/trackers/*.rs`, `src/history.rs`, `src/webhooks.rs`, `src/engine.rs`, `src/feed.rs`, `src/main.rs`, `src/api/mod.rs`, `src/api/admin.rs`, `src/api/tws.rs`, `src/api/metrics.rs`, `ui/index.html`, `ui/app.js`, `tests/integration_api.rs`, `README.md`, `docs/ARCHITECTURE.md`, `docs/API_ARCHITECTURE.md`, `docs/ROADMAP.md`, `docs/CHANGELOG.md`.
- **P0 · Реальный External Gateway (`src/transport/gateway.rs`, `src/trackers/mod.rs`, `src/security.rs`):**
  - Добавлен единый адаптивный слой `transport_get_html` / `transport_post_form_html`, используемый всеми 8 встроенными и декларативными адаптерами, с валидацией `validate_gateway_url` (разрешены Docker sidecar-шлюзы, заблокированы cloud metadata / link-local).
  - При `HTTP 403` / anti-bot challenge / CAPTCHA / сетевой ошибке на прямом запросе и наличии `external_gateway_url` запрос автоматически маршрутизируется через настроенный внешний шлюз (`POST` JSON-контракт `request.get` / `request.post`, `Authorization: Bearer` + `X-Gateway-Token`), а полученные `solution.cookies` автоматически сохраняются в `session_cookie_enc`.
  - В `auth_headers()` добавлены стандартные браузерные заголовки `Accept` и `Accept-Language` для снижения ложных 403.
- **P0 · Разделение идентификаторов раздач (`src/history.rs`, `src/api/tws.rs`):**
  - Разделены `listing_id` (`tws:<16-hex>` от `indexer_id` + нормализованного пути `guid`, устойчивого к смене зеркала), `content_id` (`btih:<40-hex>` для дедупликации содержимого), `revision` и `episodes_max`.
  - Обновление торрента в той же теме с новым `info_hash` и новой серией теперь корректно генерирует `release.episodes_added` и `release.infohash_changed` (с `previousInfoHash`), а уменьшение диапазона серий даёт `release.updated`, а не ложный `release.episodes_added`. Идемпотентная миграция `history.db` обновляет существующие БД без потери данных.
- **P1 · Автономный Feed Engine через `fetch_latest()` (`src/feed.rs`, `src/engine.rs`, `src/trackers/*.rs`):**
  - Отделён от общего поиска: добавлен `TrackerAdapter::fetch_latest()` (хронологический порядок, например `o=1` на RuTracker, `/` на RuTor и seleZen, `/today/` на torrent.by, опциональный `latest_path` в YAML), без сортировки по сидерам и обрезки общим лимитом.
  - Добавлены per-tracker интервалы `feed_interval_secs`, персистентная таблица `feed_checkpoints` в SQLite и корректное заполнение `FeedEngineStatus.last_error`.
- **P1 · SQLite Transactional Outbox для Webhooks (`src/history.rs`, `src/webhooks.rs`, `src/api/admin.rs`, `src/api/metrics.rs`):**
  - Доставки вебхуков сохраняются в таблице `webhook_deliveries` **в той же транзакции SQLite**, что и `release_events` (переживают рестарт контейнера и всплески нагрузки без потерь).
  - Реализована параллельная доставка (`Semaphore(8)`), экспоненциальный backoff (`5s → 20s → 60s → 300s → 900s`), `dead_letter`, автоматический retention (14д/30д), эндпоинты `GET /api/admin/webhooks/deliveries` и `POST /api/admin/webhooks/deliveries/{id}/retry`, метрики `tws_webhook_outbox_*` и отображение в Admin UI.
- **P1 · Ключ кэша и инвалидация (`src/engine.rs`, `src/api/admin.rs`):**
  - В `build_cache_key` добавлены `categories`; кэш хранит необрезанную выдачу, а `limit` применяется после чтения из кэша; настройки трекеров, перелогин и операции с YAML-адаптерами автоматически вызывают `engine.invalidate_cache()`.
- **P2 · Диагностика без потери HTML > 64 КБ (`src/transport/client.rs`, `src/transport/diagnose.rs`):**
  - Внедрён `read_body_prefix(resp, 256 * 1024)` (корректно читает префикс без `unwrap_or_default()`), добавлена проверка реального поискового эндпоинта трекера (`searchProbeUrl`, `searchAccessState`) и живой тест настроенного External Gateway (`gatewayTested`, `gatewayAccessState`).

## 2026-12-26 · v1.0.0 · Stable Release (Tracker Diagnostics, Cookie Wizard, Autonomous Feed Engine, HMAC Webhooks, YAML Hot-Reload Catalog, Full MCP & Integration Tests)

- Изменённые и добавленные файлы: `Cargo.toml`, `crates/openstream-release-parser/Cargo.toml`, `src/lib.rs`, `src/main.rs`, `src/feed.rs`, `src/webhooks.rs`, `src/transport/diagnose.rs`, `src/transport/mod.rs`, `src/trackers/declarative.rs`, `src/engine.rs`, `src/history.rs`, `src/models.rs`, `src/config.rs`, `src/storage.rs`, `src/api/mod.rs`, `src/api/admin.rs`, `src/api/mcp.rs`, `src/api/metrics.rs`, `src/api/openapi.rs`, `ui/index.html`, `ui/app.css`, `ui/app.js`, `tests/integration_api.rs`, `.env.example`, `docker-compose.yml`, `README.md`, `docs/ARCHITECTURE.md`, `docs/API_ARCHITECTURE.md`, `docs/ROADMAP.md`, `docs/CHANGELOG.md`.
- **Advanced Transport & Sessions (`v0.4.0`):**
  - Добавлена глубокая диагностика трекеров (`POST /api/admin/trackers/{id}/diagnose` + модалка в Admin UI): проверка каждого зеркала, HTTP-статус, `Server`, `CF-Ray`, `AccessState` и персональные рекомендации.
  - Мастер импорта Cookie (`normalize_imported_cookie`) в модалке трекера и на сервере: понимает заголовок `Cookie:`, команду `Copy as cURL` из DevTools и JSON-массив cookie из расширений браузера, плюс опция очистки сессий и поле `external_gateway_url`.
  - MCP Server расширен до полной совместимости с реальными клиентами (`GET /mcp` discovery, согласование версий `2025-03-26` и `2024-11-05`, `resources/list`, `resources/read` для `tws://trackers`, `tws://recent`, `tws://feed`, `prompts/list`, `prompts/get`).
- **Autonomous Release Monitoring (`v0.5.0`):**
  - Добавлен **Tracker Feed Engine** (`src/feed.rs`, `TWS_FEED_INTERVAL_SECS=900`, `POST /api/admin/feed/run`, метрики `tws_feed_*`), автономно собирающий свежие раздачи с включённых трекеров в SQLite WAL (`history.db`) для `/api/tws/v1/changes`.
  - Добавлены **Webhooks и подписки на события** (`src/webhooks.rs`, `/api/admin/webhooks*`, UI на вкладке `/history`): `HMAC-SHA256` подпись `X-TWS-Signature-256`, SSRF-защита (`validate_mirror_url` + `SafeDnsResolver` + запрет редиректов), retry/backoff и тестовая отправка.
- **Plugin Ecosystem (`v0.6.0`):**
  - Декларативные YAML-адаптеры переведены на горячую перезагрузку (`StdRwLock`, `/api/admin/adapters*`, `/api/admin/adapters/reload`) без пересборки и перезапуска сервиса, добавлен встроенный каталог шаблонов (`TorrentPier`, `TBDev`, `Generic UTF-8`) в Admin UI.
- **Stable Release (`v1.0.0`):**
  - Выделена библиотека `src/lib.rs` и добавлены сквозные HTTP интеграционные тесты `tests/integration_api.rs` (проверка Auth/Scopes, CSRF, SSRF Webhooks, YAML Hot-Reload, OpenAPI, Torznab, Prometheus, MCP tools/resources/prompts).
  - Полная обратная совместимость с `v0.3.x` (`PersistedState.webhooks` и новые поля `TrackerConfig` имеют `#[serde(default)]`).

## 2026-12-26 · v0.3.1 · Stability & Hardening (аудит-фиксы P0/P1/P2)

- Изменённые файлы: `Cargo.toml`, `crates/openstream-release-parser/Cargo.toml`, `src/models.rs`, `src/config.rs`, `src/security.rs`, `src/transport/classifier.rs`, `src/transport/client.rs`, `src/history.rs`, `src/engine.rs`, `src/main.rs`, `src/api/admin.rs`, `src/api/tws.rs`, `src/api/prowlarr.rs`, `src/api/torznab.rs`, `src/api/mcp.rs`, `src/api/metrics.rs`, `ui/index.html`, `.env.example`, `docker-compose.yml`, `docs/ARCHITECTURE.md`, `docs/ROADMAP.md`, `docs/CHANGELOG.md`.
- **P0 · Cooldown isolation:** добавлен отдельный флаг `SearchRequest.ignore_cooldown` (`true` только для админского `POST /api/admin/trackers/{id}/test`). Клиентский `?bypass_cache=true` больше не обходит активный `429 Retry-After` backoff и Circuit Breaker.
- **P0 · SSRF-граница для прокси:** `validate_proxy_url` блокирует cloud metadata и link-local адреса (`169.254.0.0/16`, `metadata.google.internal`, `fe80::/10`), сохраняя совместимость с локальными/Docker sidecar-прокси; модель угроз прокси-режима явно задокументирована в `docs/ARCHITECTURE.md`.
- **P1 · Точность классификатора HTML (HTTP 200):** в `classify_html_body()` добавлена проверка `looks_like_normal_tracker_page()` — исключены ложные срабатывания на обычных страницах выдачи с упоминанием `ddos-guard`/`turnstile` в футере и добавлено определение общих CAPTCHA-заглушек на HTTP 200 (`g-recaptcha`, `h-captcha`, `cap_sid`).
- **P1 · `ClientPool` double-checked locking:** устранена гонка создания дублирующих `reqwest::Client` при одновременной инициализации.
- **P1 · Полностью неблокирующий SQLite и bounded history writer:** все чтения истории (`changes_since`, `recent_releases`, `stats`) в HTTP/MCP/Metrics переведены на `tokio::task::spawn_blocking`; запись истории перенесена в выделенный поток `tws-history-writer` с ограниченной очередью (`64` батча, `try_send` backpressure и метрика `tws_history_dropped_batches_total`).
- **P1 · Per-HTTP-request rate limiting:** `governor` теперь списывает токен перед каждым отдельным HTTP-запросом (`login`, `search`, failover по зеркалам, retry после auto-relogin).
- **P2 · Memory-weighted Moka cache:** кэш ограничен по оценочному объёму памяти (`TWS_CACHE_MAX_MB`, по умолчанию `16 MiB` через `.weigher(...)`).
- **P2 · Полная семантическая валидация `.torrent` (BEP-3 / BEP-52):** `validate_bencode_torrent` проверяет, что `info` является словарём с непустым `name`, `piece length > 0`, корректным `pieces` (длина кратна 20) и `length`/`files` (или `meta version == 2` + `file tree`).

## 2026-12-26 · v0.3.0 · Core Hardening, Adaptive Transport, Release Parser v2, SQLite WAL History, SSE, YAML-адаптеры, Prometheus, OpenAPI 3.1 и MCP Server

- Изменённые и добавленные файлы: `Cargo.toml`, `crates/openstream-release-parser/*`, `src/transport/*`, `src/history.rs`, `src/trackers/declarative.rs`, `src/trackers/*.rs`, `src/engine.rs`, `src/storage.rs`, `src/config.rs`, `src/security.rs`, `src/models.rs`, `src/main.rs`, `src/api/mod.rs`, `src/api/tws.rs`, `src/api/admin.rs`, `src/api/prowlarr.rs`, `src/api/torznab.rs`, `src/api/metrics.rs`, `src/api/openapi.rs`, `src/api/mcp.rs`, `ui/index.html`, `ui/app.css`, `ui/app.js`, `Dockerfile`, `docker-compose.yml`, `.env.example`, `.github/workflows/ci.yml`, `README.md`, `docs/ARCHITECTURE.md`, `docs/API_ARCHITECTURE.md`, `docs/ROADMAP.md`, `docs/declarative-tracker.example.yaml`, `docs/CHANGELOG.md`.
- **Core Hardening (P0/P1):**
  - Cancellation-safe Singleflight (RAII `InflightGuard`, исключающий зависание ожидающих запросов при отмене ведущей задачи).
  - Строгая SSRF-защита: `SafeDnsResolver` (блокировка DNS rebinding в loopback/private/link-local/CGNAT/ULA) и `RedirectPolicy` на каждый хоп для поиска и скачивания.
  - Production-гейт конфигурации (`AppConfig::validate_startup` запрещает запуск со слабым паролем или стандартным `TWS_MASTER_KEY` в production) и доверенные прокси `TWS_TRUSTED_PROXIES` с `ConnectInfo<SocketAddr>`.
  - Пул долгоживущих HTTP-клиентов `ClientPool` по трекеру (переиспользование TCP/TLS-сессий).
  - Потоковый лимит чтения `read_body_limited` (`10 MiB` для `.torrent`, `8 MiB` для HTML) и структурная bencode-валидация `.torrent` с проверкой ключа `info`.
  - Учёт `enabled` при явной передаче `indexer_ids` и возврат `400 Bad Request` при неизвестных `slug`/`ID` в Native API.
  - In-memory SHA-256 индекс API-ключей в `StateStore` (`O(1)` проверка без write-lock и без AES-расшифровки).
  - Общий бюджет времени поиска (`TWS_SEARCH_DEADLINE_MS`), `Semaphore` (`TWS_SEARCH_MAX_CONCURRENCY`) и возврат частичных результатов (`partial: true`).
- **Adaptive Transport Engine & Tracker Health:**
  - Типизированный `AccessState`, `ResponseClassifier`, авто-перелогин `1×` при `SessionExpired`, адаптивный `Retry-After` / cooldown backoff, новый `POST /api/admin/trackers/{id}/reset`.
  - Сводная панель Tracker Health (`Доступны / Требуют внимания / Недоступны / Отключены`), бейджи `AccessState`, средняя латентность, статус сессии, подсказки действий и `capabilities` в Admin UI и `/api/tws/v1/trackers`.
- **Smart Search & `openstream-release-parser` v2.0:**
  - Парсер выделен в отдельный workspace crate `crates/openstream-release-parser`: нормализация названий, абсолютная нумерация серий аниме, релиз-группы, аудиокодеки/каналы, `PROPER`/`REPACK`/`REMUX`, явный `DynamicRange` (`SDR` vs `Unknown`), `confidence`.
  - Стабильный `releaseId`, дедупликация по `infoHash` (`?dedupe=true`, `duplicateCount`, `altIndexers`) и SSE Streaming Search (`GET /api/tws/v1/search/stream`).
- **Release Intelligence (SQLite WAL):** встроенное хранилище `/data/history.db`, инкрементальная лента `GET /api/tws/v1/changes?cursor=...`, `GET /api/tws/v1/recent` и `GET /api/tws/v1/rss`.
- **Extensibility, Observability & AI:** декларативные YAML-адаптеры (`<TWS_DATA_DIR>/trackers/*.yaml`), `GET /api/tws/v1/openapi.json`, Prometheus `GET /metrics`, JSON-RPC 2.0 MCP Server (`POST /mcp`) и feature-detected WebMCP в Admin UI.
- **Admin UI и доступность всех адресов из меню (`v0.3.0`):** добавлены разделы **«История»** (`/history` — события SQLite WAL + недавние раздачи + RSS/JSON ссылки), **«Парсер»** (`/parser` — интерактивная песочница `openstream-release-parser v2.0` с примерами и JSON) и панель прямых ссылок на все эндпоинты (`/api/tws/v1/openapi.json`, `/metrics`, `/healthz`, `/ping`, `/api/tws/v1/rss`, `/api/tws/v1/changes`, `/api/tws/v1/recent`, `/torznab/all/api?t=caps`) на вкладке **«API»** (`/clients`).
- **CI & Docker:** `.github/workflows/ci.yml`, регрессионные HTML-фикстуры для всех 8 адаптеров, встроенный `--healthcheck` в `Dockerfile` и `docker-compose.yml` (с сохранением `curl` в runtime-образе для совместимости с healthcheck Coolify).
- **Миграции / обратная совместимость:** все существующие эндпоинты Prowlarr, Torznab и TWS Native API v1 обратно совместимы; `history.db` создаётся автоматически при старте. В `docker-compose.yml` переменные `TWS_ADMIN_PASSWORD` и `TWS_MASTER_KEY` теперь обязательны (в production-деплое Coolify они уже заданы).

## 2026-12-26 · v0.2.2 · Фикс кеша ассетов Cloudflare (cache-busting), иконка Magnet Beacon и улучшение верстки

- Изменённые и добавленные файлы: `src/api/ui.rs`, `ui/favicon.svg`, `ui/index.html`, `ui/app.css`, `ui/app.js`, `Cargo.toml`, `docs/ARCHITECTURE.md`, `docs/CHANGELOG.md`.
- **Устранена поломка верстки и ложные перезагрузки вкладок за Cloudflare:** в `src/api/ui.rs` внедрён автоматический content-hash cache-busting (`?v={{V}}` на `/app.css`, `/app.js`, `/theme-init.js`, `/favicon.svg`), `Cache-Control: no-store` для HTML-страниц и `immutable` для версионированных ассетов. Добавлены unit-тесты на версионирование и SPA-маршруты.
- **Иконка проекта (вариант 5 — Magnet Beacon):** добавлен векторный `ui/favicon.svg`, подключённый как favicon и логотип в шапке и на экране входа.
- **Улучшение верстки и технической части:** центрированная шапка `.topbar-inner` для ultrawide/4K, Container Queries (`@container search-panel`) для панели поиска и фильтров, вынесенный футер фильтров с кнопкой «Сбросить фильтры», векторные SVG-иконки переключателя темы (`System / Light / Dark`), делегированный SPA-роутинг `[data-nav]`, `scroll-padding-top` и адаптивные touch-targets (`44px` при `pointer: coarse`).

## 2026-12-26 · v0.2.1 · URL-навигация Admin UI, тогл трекеров и темы (Light / Dark / System)

- Изменённые и добавленные файлы: `ui/theme-init.js`, `ui/index.html`, `ui/app.css`, `ui/app.js`, `Cargo.toml`, `docs/CHANGELOG.md`.
- **URL-ссылки на все разделы:** вкладки админки переведены на семантические `<a href>` ссылки (`/search`, `/trackers`, `/clients`, `/system`) с `aria-current="page"`, поддержкой `history.pushState`/`popstate`, средним кликом/новой вкладкой, динамическим `document.title` и сохранением фильтров поиска в query-параметрах `/search?q=...`.
- **Тогл включения/выключения на карточках трекеров:** добавлен доступный переключатель `<input type="checkbox" switch role="switch">` прямо в шапке каждой карточки трекера с мгновенным сохранением через `PATCH /api/admin/trackers/{id}` и откатом при ошибке.
- **Светлая и тёмная тема с синхронизацией системы:** реализованы 3 режима (`Система` / `Светлая` / `Тёмная`) через `<meta name="color-scheme" content="light dark">`, CSS `light-dark()`, CSP-совместимый `ui/theme-init.js` (без FOUC и без inline-скриптов) и синхронизацию между вкладками через `storage` event.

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
