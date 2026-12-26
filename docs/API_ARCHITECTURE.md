# API-архитектура OpenStream TWS

## 1. Аутентификация и права (Scopes)

Для клиентских API (`/api/tws/v1/*`, `/api/v1/*`, `/{indexerId}/download`, `/torznab/*`) используется API-ключ:
- заголовок `X-Api-Key: <key>` (рекомендуется, чтобы ключ не попадал в логи прокси);
- или query-параметр `?apikey=<key>` (для совместимости с Prowlarr / Torznab).

Каждый ключ хранится в `data/state.json` зашифрованным (`AES-256-GCM`) и имеет набор прав (`scopes`):
- `search` — поиск раздач (`/api/tws/v1/search`, `/api/tws/v1/parse`, `/api/v1/search`, `/torznab/*`);
- `download` — скачивание `.torrent` / редирект на `magnet` (`/{indexerId}/download`);
- `read_trackers` — получение списка трекеров и их статуса (`/api/tws/v1/trackers`).

## 2. OpenStream TWS Native API v1 (рекомендуется для AniSync)

### `GET /api/tws/v1/search`
Поиск по включённым трекерам с серверной фильтрацией и распарсенными метаданными.

| Параметр | Пример | Описание |
|---|---|---|
| `q` | `Harry Potter 2026` | Поисковый запрос |
| `imdb_id` | `tt1234567` | IMDb ID (опционально) |
| `trackers` | `rutor,nnmclub` или `1,2` | Ограничить поиск указанными трекерами |
| `quality` | `2160p,1080p` | Разрешение (`2160p`, `1080p`, `720p`, `480p`) |
| `hdr` | `dv,hdr10+,hdr,sdr` | HDR-профиль |
| `source` | `web-dl,bdremux` | Источник видео (`WEB-DL`, `WEBRip`, `BDRemux`, `BDRip`, `Blu-Ray`, `HDRip`, `HDTV`) |
| `audio` | `ru,dub,mvo` | Языки (`ru`, `en`, `uk`, `ja`) и/или типы озвучки (`DUB`, `MVO`, `DVO`, `AVO`, `Original`) |
| `studio` | `Movie Dubbing,LostFilm` | Фильтр по студии озвучки (подстрока) |
| `subtitles` | `true` / `false` | Наличие субтитров |
| `season` | `1` | Номер сезона |
| `only_video` | `true` | Исключить аудиокниги, игры, музыку и софт |
| `min_seeders` | `5` | Минимальное количество сидов |
| `min_size_gb` / `max_size_gb` | `1.5` / `25` | Диапазон размера в ГБ |
| `sort` | `seeders` \| `size` \| `size_asc` \| `date` \| `relevance` | Сортировка результатов |
| `limit` | `50` | Лимит выдачи (`1..500`, по умолчанию `200`) |
| `bypass_cache` | `true` | Обойти Moka TTL-кэш |

Пример элемента `releases[]`:
```json
{
  "title": "Гарри Поттер / Harry Potter / S1E1-2 of 8 (2026) WEB-DL [H.265/2160p] [4K, HDR10+, DV 8.1 10-bit] Movie Dubbing, Postmodern (обновляемая)",
  "guid": "https://rutor.info/torrent/...",
  "indexer": "RuTor",
  "indexerId": 1,
  "size": 18038862643,
  "seeders": 420,
  "leechers": 31,
  "magnetUrl": "magnet:?xt=urn:btih:...",
  "downloadUrl": "http://openstream-tws:9117/1/download?...",
  "metadata": {
    "year": 2026,
    "season": 1,
    "episodes": { "from": 1, "to": 2, "total": 8, "isFullSeason": false },
    "resolution": "2160p",
    "source": "WEB-DL",
    "codec": "HEVC",
    "hdr": ["DV", "HDR10+", "10-bit"],
    "audioTypes": [],
    "audioLanguages": ["ru"],
    "studios": ["Movie Dubbing", "Postmodern"],
    "hasSubtitles": false,
    "subtitleLanguages": [],
    "isUpdated": true,
    "isVideo": true
  }
}
```

### `GET /api/tws/v1/trackers`
Возвращает список трекеров, их `id`, `slug`, `enabled` и текущее состояние (`ok`, `degraded`, `circuit_open`, `disabled`, `unknown`).

### `GET /api/tws/v1/parse?title=...`
Разбирает произвольное название раздачи в структуру `ReleaseMetadata` (удобно для отладки правил фильтрации в AniSync).

## 3. Prowlarr-compatible API и Torznab

- `GET /api/v1/system/status` — статус инстанса (drop-in Prowlarr).
- `GET /api/v1/search?query=...&includeMetadata=true` — полная совместимость с Prowlarr; опциональный `includeMetadata=true` добавляет объект `metadata` к каждому релизу.
- `GET /{indexerId}/download?guid=...` — скачивание `.torrent` (с SSRF-проверкой хоста и лимитом 10 МиБ) или `302` на `magnet:`.
- `GET /torznab/all/api` и `GET /torznab/{indexerId}/api` — Torznab XML для Sonarr/Radarr/qBittorrent.

## 4. Admin Management API (`/api/admin/*`)

- Cookie-сессия `tws_admin_session` (`HttpOnly; SameSite=Strict`, `Secure` при HTTPS/конфиге), TTL 7 дней.
- Все мутирующие запросы (`POST`, `PATCH`, `DELETE`, кроме `/api/admin/login`) требуют заголовок `X-CSRF-Token`, выданный при входе или `GET /api/admin/me`.
- `/api/admin/login` защищён лимитом `5 неудачных попыток / 15 мин` на IP (`429 Too Many Requests` + `Retry-After`).
- `POST /api/admin/api-keys/{id}/reveal` — разовое раскрытие зашифрованного ключа с записью в аудит-лог.
- `POST /api/admin/sessions/revoke-all` — отзыв всех активных сессий администратора.
