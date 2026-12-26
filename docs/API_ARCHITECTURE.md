# API-архитектура OpenStream TWS

> **Версия:** `0.3.0`  
> **OpenAPI 3.1:** `GET /api/tws/v1/openapi.json`

## 1. Аутентификация и права (Scopes)

Для клиентских API (`/api/tws/v1/*`, `/api/v1/*`, `/{indexerId}/download`, `/torznab/*`, `/metrics`, `/mcp`) используется API-ключ:
- заголовок `X-Api-Key: <key>` (рекомендуется; для `/mcp` также поддерживается `Authorization: Bearer <key>`);
- или query-параметр `?apikey=<key>` (для совместимости с Prowlarr / Torznab / RSS).

Проверка ключа выполняется за `O(1)` по in-memory SHA-256 индексу. Поддерживаемые `scopes`:
- `search` — поиск, SSE-стриминг, парсер, лента изменений, недавние раздачи, RSS, MCP;
- `download` — скачивание `.torrent` / редирект на `magnet` (`/{indexerId}/download`);
- `read_trackers` — список трекеров, их `capabilities` / `AccessState` и Prometheus `/metrics`.

## 2. OpenStream TWS Native API v1

### `GET /api/tws/v1/search`
Структурированный поиск по включённым трекерам с общим бюджетом времени (`TWS_SEARCH_DEADLINE_MS`), серверной фильтрацией, метаданными парсера v2.0 и дедупликацией.

| Параметр | Пример | Описание |
|---|---|---|
| `q` | `Harry Potter 2026` | Поисковый запрос |
| `imdb_id` | `tt1234567` | IMDb ID (опционально) |
| `trackers` | `rutor,nnmclub` или `1,2` | Ограничить поиск указанными трекерами (неизвестные slug/ID → `400 Bad Request`; отключённые трекеры не опрашиваются) |
| `quality` | `2160p,1080p` | Разрешение (`2160p`, `1080p`, `720p`, `480p`) |
| `hdr` | `dv,hdr10+,hdr,sdr` | HDR-профиль (отличает явный `SDR` от `unknown`) |
| `source` | `web-dl,bdremux` | Источник видео |
| `audio` | `ru,dub,mvo,atmos,flac` | Языки, типы озвучек и аудиокодеки |
| `studio` | `Movie Dubbing,LostFilm` | Фильтр по студии озвучки |
| `subtitles` | `true` / `false` | Наличие субтитра |
| `season` | `1` | Номер сезона |
| `only_video` | `true` | Исключить аудиокниги, саундтреки, игры и софт |
| `dedupe` | `true` | Дедупликация одинаковых `infoHash` между трекерами (остаётся версия с макс. сидами, заполняются `duplicateCount` и `altIndexers`) |
| `min_seeders` | `5` | Минимальное число сидов |
| `min_size_gb` / `max_size_gb` | `1.5` / `25` | Диапазон размера в ГБ |
| `sort` | `seeders` \| `size` \| `size_asc` \| `date` \| `relevance` | Сортировка результатов |
| `limit` | `50` | Лимит выдачи (`1..500`, по умолчанию `200`) |
| `bypass_cache` | `true` | Обойти Moka TTL-кэш |

Каждый элемент `releases[]` содержит стабильный `releaseId` (`btih:<hash>` или `tws:<sha256-prefix>`) и расширенный объект `metadata` (`parserVersion: "2.0"`, `normalizedTitle`, `dynamicRange`, `audioCodecs`, `audioChannels`, `releaseGroup`, `isProper`, `isRepack`, `isRemux`, `confidence`, абсолютная нумерация серий `isAbsolute`). В корне ответа передаётся `partial: boolean` (если сработал общий search deadline) и `diagnostics[]` с `access_state` и `http_status`.

### `GET /api/tws/v1/search/stream` (SSE)
Потоковый поиск (`text/event-stream`). Поддерживает те же фильтры, что и `/api/tws/v1/search`.
- `event: tracker` — `{ diagnostic, releases }` сразу по мере ответа каждого трекера;
- `event: done` — `{ partial, latencyMs }` по завершении всех задач или по дедлайну.

### `GET /api/tws/v1/trackers`
Возвращает список трекеров, их `capabilities` (`supportsImdb`, `supportsMovies`, `supportsTv`, `supportsAnime`, `encoding`, `declarative`) и live-телеметрию Adaptive Transport (`status`, `accessState`, `lastHttpStatus`, `lastLatencyMs`, `avgLatencyMs`, `sessionStatus`, `retryAfterSecs`, `lastError`).

### `GET /api/tws/v1/parse?title=...`
Разбирает название раздачи с помощью `openstream-release-parser` v2.0.

### `GET /api/tws/v1/changes?cursor=0&limit=100`
Инкрементальная лента изменений из SQLite WAL для AniSync и автоматизаций.
Возвращает `{ cursor, nextCursor, count, events }`. Типы событий:
- `release.created`
- `release.updated`
- `release.episodes_added`
- `release.infohash_changed`

### `GET /api/tws/v1/recent?limit=50` и `GET /api/tws/v1/rss?limit=50`
Список последних обнаруженных раздач в JSON и RSS 2.0 (`application/rss+xml`).

### `GET /api/tws/v1/openapi.json`
Полная спецификация OpenAPI 3.1.

## 3. Prowlarr-compatible API и Torznab

- `GET /api/v1/system/status` — статус инстанса (drop-in Prowlarr).
- `GET /api/v1/search?query=...&includeMetadata=true` — полная совместимость с Prowlarr + опциональный `metadata`.
- `GET /{indexerId}/download?guid=...` — скачивание `.torrent` (SSRF-проверка хоста, DNS и всех редиректов, потоковый лимит `10 MiB`, валидация bencode) или `302` на `magnet:`.
- `GET /torznab/all/api` и `GET /torznab/{indexerId}/api` — Torznab XML для Sonarr/Radarr/qBittorrent.

## 4. Наблюдаемость и AI-интеграции

- `GET /metrics` — Prometheus Exposition Format 0.0.4 (uptime, hit/miss кэша, SQLite-история, RSS-память процесса, per-tracker счётчики запросов/ошибок, средняя латентность и статус).
- `POST /mcp` — Model Context Protocol (MCP) JSON-RPC 2.0 Streamable HTTP (`initialize`, `ping`, `tools/list`, `tools/call`: `tws_search`, `tws_parse_title`, `tws_list_trackers`, `tws_changes`, `tws_recent`).

## 5. Admin Management API (`/api/admin/*`)

- Cookie-сессия `tws_admin_session` (`HttpOnly; SameSite=Strict`, `Secure` при HTTPS), TTL 7 дней, `X-CSRF-Token` на мутирующие запросы.
- `/api/admin/login` защищён лимитом `5 попыток / 15 мин` на IP с проверкой доверенных прокси (`TWS_TRUSTED_PROXIES`).
- `POST /api/admin/trackers/{id}/reset` — сброс паузы / Circuit Breaker и backoff трекера.
- `POST /api/admin/api-keys/{id}/reveal` — разовое раскрытие ключа с записью в аудит-лог.
- `POST /api/admin/sessions/revoke-all` — отзыв всех активных сессий администратора.
