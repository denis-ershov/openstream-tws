# API-архитектура OpenStream TWS

> **Версия:** `1.1.3` (права, временные разрешения и диагностика)
> **OpenAPI 3.1:** `GET /api/tws/v1/openapi.json`

## 1. Аутентификация и права (Scopes)

Для клиентских API (`/api/tws/v1/*`, `/api/v1/*`, `/{indexerId}/download`, `/torznab/*`, `/metrics`, `/mcp`) используется API-ключ:
- заголовок `X-Api-Key: <key>` (рекомендуется; для `/mcp` также `Authorization: Bearer <key>`);
- старый входной параметр `apikey` сохранён для совместимости там, где он поддерживался. Заголовок имеет приоритет. Не передавайте секреты в URL.

Проверка ключа выполняется за `O(1)` по in-memory SHA-256 индексу. Поддерживаемые `scopes`: `search`, `download`, `read_trackers`.

## 2. OpenStream TWS Native API v1 (Stable)

- `GET /api/tws/v1/search` — структурированный поиск с `openstream-release-parser` v2.0, фильтрами (`quality`, `hdr`, `source`, `audio`, `studio`, `subtitles`, `season`, `only_video`, `min_seeders`, `min_size_gb`, `max_size_gb`, `sort`, `limit`, `bypass_cache`), дедупликацией по `infoHash` (`dedupe=true`, `duplicateCount`, `altIndexers`), раздельными `listingId` / `contentId` (обратно совместимый `releaseId`) и флагом `partial`. Неизвестные `trackers` → `400 Bad Request`; отключённые трекеры исключены; `bypass_cache` не обходит cooldown.
- `GET /api/tws/v1/search/stream` — SSE Streaming Search (`event: tracker`, `event: done`).
- `GET /api/tws/v1/trackers` — список трекеров, `capabilities` и live `AccessState` телеметрия.
- `GET /api/tws/v1/parse?title=...` — разбор названия раздачи (`openstream-release-parser` v2.0).
- `GET /api/tws/v1/changes?cursor=0&limit=100` — автономная инкрементальная лента изменений из SQLite WAL (`release.created`, `release.updated`, `release.episodes_added`, `release.infohash_changed` с полями `listingId`, `contentId`, `revision`, `previousInfoHash`), наполняемая `TrackerFeedEngine` (`fetch_latest()`) и поисками.
- `GET /api/tws/v1/recent?limit=50` и `GET /api/tws/v1/rss?limit=50` — свежие раздачи (JSON и RSS 2.0).
- `GET /api/tws/v1/openapi.json` — полная спецификация OpenAPI 3.1.

## 3. Prowlarr-compatible API & Torznab XML

- `GET /api/v1/system/status`, `GET /api/v1/search` (с `?includeMetadata=true`), `GET /{indexerId}/download?guid=...` (BEP-3/BEP-52 проверка `.torrent` или `302` на `magnet:`).
- `GET /torznab/all/api` и `GET /torznab/{indexerId}/api` (`caps`, `search`, `tvsearch`, `movie`).

## 4. Наблюдаемость и AI (Prometheus & MCP)

- `GET /metrics` — Prometheus Exposition 0.0.4 (uptime, cache hits/misses/entries, SQLite releases/events/dropped_batches, Tracker Feed Engine stats, RSS-память процесса, per-tracker метрики).
- `GET /mcp` — Streamable HTTP MCP discovery metadata.
- `POST /mcp` — JSON-RPC 2.0 MCP Server (версии `2025-03-26` и `2024-11-05`):
  - `tools/list`, `tools/call`: `tws_search`, `tws_parse_title`, `tws_list_trackers`, `tws_changes`, `tws_recent`;
  - `resources/list`, `resources/read`: `tws://trackers`, `tws://recent`, `tws://feed`;
  - `prompts/list`, `prompts/get`: `find_best_release`.

## 5. Admin Management API (`/api/admin/*`)

Требует `HttpOnly; SameSite=Strict` cookie-сессию + `X-CSRF-Token` на мутирующие запросы:
- Сессии: `POST /login`, `POST /logout`, `GET /me`, `POST /sessions/revoke-all`.
- Обзор и трекеры: `GET /overview`, `GET /trackers`, `PATCH /trackers/{id}` (мастер нормализации Cookie, `external_gateway_url` + `external_gateway_token`, `feed_interval_secs`, автоматическая инвалидация поискового кэша), `POST /trackers/{id}/test`, `POST /trackers/{id}/relogin`, `POST /trackers/{id}/reset`, `POST /trackers/{id}/diagnose` (проверка главной, поиска и External Gateway).
- Автономный мониторинг, автотест и Webhooks (SQLite Outbox): `POST /feed/run`, `GET/PATCH /autotest`, `POST /autotest/run`, `GET/POST /webhooks`, `PATCH/DELETE /webhooks/{id}`, `POST /webhooks/{id}/test`, `GET /webhooks/deliveries`, `POST /webhooks/deliveries/{id}/retry`.
- Декларативные YAML-адаптеры (Hot-Reload): `GET /adapters/catalog`, `GET/POST /adapters`, `DELETE /adapters/{slug}`, `POST /adapters/reload`.
- Ключи, кэш, логи: `GET/POST /api/admin/api-keys`, `POST /api-keys/{id}/reveal`, `DELETE /api-keys/{id}`, `POST /cache/clear`, `GET /logs`.

## 6. Изменения контракта в 1.1.3

- При создании ключа отсутствие поля scopes сохраняет прежний набор прав. Пустой массив и неизвестные значения дают HTTP 400. Torznab требует search для поиска. Для caps ключ не требуется. Чтение tws://trackers и вызов tws_list_trackers в MCP требуют read_trackers.
- Сформированные TWS ссылки не содержат ключа API. Native API и MCP предполагают передачу X-Api-Key при скачивании. Prowlarr возвращает дополнительное поле downloadGrant, Torznab — атрибут twsdownloadgrant, если исходный ключ имеет search и download и цель не magnet. Разрешение действует 15 минут для пары индекса и адреса раздачи, повторно применимо до истечения срока или отзыва ключа. Передавать только в заголовке X-TWS-Download-Grant при GET /{indexerId}/download. Хранить как секрет. Клиенты без поддержки заголовков требуют адаптации. Отключённые трекеры не обслуживают загрузки.
- В SSE события tracker содержат предварительные результаты отдельных источников. Поле releases события done заменяет предварительный список и учитывает глобальный лимит, сортировку и дедупликацию. partial отражает и ошибки отдельных источников.
- В режиме search автотест возвращает skipped=true при пропуске из-за паузы. Пропуски не входят в passed и failed и не меняют счётчик автоотключения. В диагностике HTTP главная страница, поиск и шлюз имеют отдельные статусы и задержки.
- В админке proxy_url возвращается маской. Отсутствие поля или неизменённая маска сохраняет настройку, пустая строка очищает её. Перед сменой основного зеркала или подключением нового шлюза нужно отдельным запросом очистить прежние реквизиты. Изменение имени пользователя сбрасывает прежний пароль, изменение пароля сбрасывает cookies и сессию.
