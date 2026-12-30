<div align="center">

<img src="ui/favicon.svg" alt="OpenStream TWS Logo" width="76" height="76" />

# OpenStream TWS

**Lightweight, API-first Torrent Discovery & Release Intelligence Engine written in Rust.**

*A fast, single-binary alternative to Prowlarr for **AniSync**, Sonarr, Radarr, qBittorrent, and AI agents (MCP) — with structured release metadata, SQLite WAL change tracking, HMAC webhooks, hot-reload YAML adapters, and zero mandatory external services.*

<p>
  <a href="https://github.com/denis-ershov/openstream-tws/actions/workflows/ci.yml"><img src="https://github.com/denis-ershov/openstream-tws/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="https://github.com/denis-ershov/openstream-tws/releases"><img src="https://img.shields.io/github/v/release/denis-ershov/openstream-tws?include_prereleases&style=flat-square&color=6366f1" alt="Release" /></a>
  <img src="https://img.shields.io/badge/Rust-2024-orange?style=flat-square&logo=rust" alt="Rust 2024" />
  <img src="https://img.shields.io/badge/External%20Deps-0-10b981?style=flat-square" alt="Zero External Deps" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-blue?style=flat-square" alt="MIT License" /></a>
</p>

**English** | [Русский](README.ru.md)

</div>

---

## Why OpenStream TWS?

Traditional torrent indexers ship heavy runtimes, hundreds of brittle scrapers, and raw unparsed titles. **OpenStream TWS** (*Torrent Watch Service*) focuses on **reliability, tiny resource footprint, and structured release intelligence** in one self-contained Rust binary:

| Metric | Measured (`--release`) | Target Budget |
| :--- | :--- | :--- |
| **Static binary size** (SQLite + rustls + embedded UI) | **`~10.1 MB`** | `≤ 50 MB` |
| **Cold start** | **`~0.56 s`** | `≤ 1 s` |
| **Idle RAM** (Working Set / Private) | **`~9.3 MB`** / `2.8 MB` | `10–25 MB` |
| **Active search RAM** (120+ releases, 100 req) | **`~18.1 MB`** / `7.1 MB` | `30–80 MB` |
| **Cached search latency** (parsing + deduplication) | **`p50 = 2.6 ms`** · **`p95 = 6.7 ms`** | `≤ 10 ms` |
| **Mandatory external services** | **`0`** *(no PostgreSQL, Redis, Node.js, or Chromium)* | `0` |

---

## Key Capabilities

- **TWS Native API v1 & Release Parser v2.0** — Powered by the standalone, WASM-ready [`openstream-release-parser`](crates/openstream-release-parser) crate: extracts normalized title, year, season, episode ranges & absolute anime numbering, resolution, source, codec, explicit `DynamicRange` (`DV`, `HDR10+`, `HDR`, `SDR` vs `Unknown`), audio codecs/channels, voiceover types (including Cyrillic RuTor tags `| Д |`, `| Р |`, `| Л |`, `| А |`), dubbing studios, subtitles, `PROPER`/`REPACK`/`REMUX`, and confidence score.
- **Drop-in Ecosystem Compatibility** — Works out of the box with **AniSync**, **Sonarr**, **Radarr**, **Bazarr**, and **qBittorrent** via Prowlarr REST API (`/api/v1/*`, `/{id}/download`) and Torznab XML (`/torznab/all/api`, `/torznab/{id}/api`), plus **OpenAPI 3.1** (`/api/tws/v1/openapi.json`) and **Prometheus** (`/metrics`).
- **Release Intelligence (SQLite WAL)** — Separates `listingId` (stable per-topic ID resilient to mirror changes), `contentId` (`btih:<infoHash>`), `revision`, and structured `EpisodeSet` (`{ season, from, to, total }`). Accurately emits `release.created`, `release.episodes_added`, `release.infohash_changed`, and `release.updated` via `GET /api/tws/v1/changes?cursor=...`, `/recent`, and `/rss`.
- **Reliable Webhooks (Transactional Outbox)** — Delivery jobs are persisted in SQLite (`webhook_deliveries`) in the exact same transaction as `release_events` — surviving restarts with zero event loss. Parallel delivery (`Semaphore(8)`), `HMAC-SHA256` (`X-TWS-Signature-256`), exponential backoff, dead-letter queue, and one-click retry in Admin UI.
- **Adaptive Transport & Diagnostics** — Connection-pooled `ClientPool`, cancellation-safe Singleflight, memory-weighted Moka cache (`TWS_CACHE_MAX_MB`), IMDb-capability routing, per-HTTP-request `governor` rate limiting, `Retry-After` / HTTP 503 / Circuit Breaker cooldowns, `1×` auto-relogin with per-tracker login serialization, Cookie Import Wizard (`Cookie:`, `Copy as cURL`, JSON), explicit CAPTCHA/challenge classification, and optional **External Gateway** routing (allowlisted via `TWS_TRUSTED_GATEWAY_URLS`) with `cf_clearance` + `User-Agent` handoff and direct retry after cookie-less gateways (Byparr).
- **Hot-Reload Declarative YAML Adapters** — Ships with **8 built-in trackers** (`RuTor`, `NoNaMe Club`, `BigFANGroup`, `Kinozal (M)`, `RuTracker.org`, `seleZen`, `RiperAM`, `torrent.by`) plus a built-in template catalog and zero-downtime hot-reload for custom YAML adapters (`/data/trackers/*.yaml`).
- **Configurable Lightweight Auto-Test** — Background or on-demand tracker health checks (`search` mode fetches at most `1` release per tracker without polluting cache or history; `diagnose` mode verifies mirrors, search probes, and gateways), auto-relogin on `SessionExpired`, and optional auto-disable after N consecutive failures.
- **AI-Ready (MCP Server + WebMCP)** — Built-in Streamable HTTP **Model Context Protocol** JSON-RPC 2.0 server (`GET`/`POST /mcp`, protocol versions `2025-03-26` & `2024-11-05`) exposing `tools`, `resources`, and `prompts`.
- **Embedded Admin UI (RU / EN)** — Zero-framework Vanilla JS + CSS embedded via `rust-embed`, Light / Dark / System theme without FOUC, full URL navigation (`/search`, `/trackers`, `/history`, `/parser`, `/clients`, `/system`), and strict CSP.

---

## Architecture

```mermaid
flowchart TB
    Clients["AniSync · Sonarr / Radarr · AI Agents (MCP) · Admin UI"]
    Clients --> HTTP["Axum 0.8 + Security Middleware<br/>(CSP · CSRF · Login RL · Trusted Proxy · Same-Origin CORS)"]

    subgraph APIs["API Surface"]
        Native["TWS Native API v1<br/>/search · /search/stream (SSE) · /changes · /recent · /rss · /openapi.json"]
        Compat["Prowlarr API & Torznab XML<br/>/api/v1/* · /torznab/*"]
        Obs["Prometheus /metrics · MCP /mcp · Admin /api/admin/*"]
    end

    HTTP --> APIs
    APIs --> Core["SearchEngine + Release Parser v2.0<br/>Memory-Weighted Moka Cache · Cancellation-Safe Singleflight<br/>Global Deadline · Semaphore · Circuit Breaker · Auto-Test · Feed Engine"]

    Core --> Transport["Adaptive Transport Engine<br/>ClientPool · SafeDnsResolver · BEP-3/52 Validator<br/>ResponseClassifier (AccessState) · Trusted External Gateway"]
    Transport --> Adapters["8 Built-in Rust Adapters + Hot-Reload YAML Catalog"]

    Core --> State["StateStore (state.json)<br/>AES-256-GCM Secrets · O(1) SHA-256 API Key Index"]
    Core --> SQLite["ReleaseHistoryStore (SQLite WAL)<br/>listing_id / content_id / EpisodeSet<br/>feed_checkpoints · webhook_deliveries (Outbox)"]
    SQLite --> Webhooks["WebhookDispatcher<br/>Parallel Delivery · HMAC-SHA256 · Backoff & Dead-Letter"]
```

---

## Quick Start

### Docker Compose (Recommended)

```bash
git clone https://github.com/denis-ershov/openstream-tws.git
cd openstream-tws
cp .env.example .env
# Edit .env and set strong TWS_ADMIN_PASSWORD (>= 12 chars) and TWS_MASTER_KEY (32+ chars)
docker compose up -d --build
```

The Admin UI will be available at `http://localhost:9117` (`/search`, `/trackers`, `/history`, `/parser`, `/clients`, `/system`).

> **Note:** In production mode (`TWS_ENV=production` or `TWS_COOKIE_SECURE=true`), TWS refuses to start with weak or default `TWS_ADMIN_PASSWORD` / `TWS_MASTER_KEY`.

### Local Development (Cargo)

```bash
cargo run
```

---

## API Examples

### Structured Search (TWS Native API v1)

```bash
curl -H "X-Api-Key: <API_KEY>" \
  "http://localhost:9117/api/tws/v1/search?q=Dune+2024&quality=2160p,1080p&audio=ru&dedupe=true&only_video=true"
```

### SSE Streaming Search

```bash
curl -N -H "X-Api-Key: <API_KEY>" \
  "http://localhost:9117/api/tws/v1/search/stream?q=Frieren"
```

### Incremental Changes Feed (SQLite WAL)

```bash
curl -H "X-Api-Key: <API_KEY>" \
  "http://localhost:9117/api/tws/v1/changes?cursor=0&limit=100"
```

### Model Context Protocol (MCP JSON-RPC 2.0)

```bash
curl -X POST http://localhost:9117/mcp \
  -H "X-Api-Key: <API_KEY>" \
  -H "Content-Type: application/json" \
  -d '{"jsonrpc":"2.0","id":1,"method":"tools/list"}'
```

### Prowlarr & Torznab Drop-in

- **Prowlarr API (AniSync):** `http://localhost:9117` (`GET /api/v1/search?query=...&includeMetadata=true`)
- **Torznab XML (Sonarr / Radarr / qBittorrent):** `http://localhost:9117/torznab/all/api`
- **OpenAPI 3.1 Spec:** `http://localhost:9117/api/tws/v1/openapi.json`
- **Prometheus Metrics:** `http://localhost:9117/metrics`

---

## Declarative YAML Adapters (Hot-Reload)

Add custom trackers (`id >= 100`) without rebuilding TWS — drop a `.yaml` file into `<TWS_DATA_DIR>/trackers/` or create it directly in Admin UI (`/trackers`). See [`docs/declarative-tracker.example.yaml`](docs/declarative-tracker.example.yaml) for a complete example:

```yaml
id: 103
slug: custom_utf8
name: Custom UTF-8 Tracker
enabled: true
requires_auth: false
mirrors:
  - https://example-tracker.org
encoding: utf-8
method: GET
search_path: "/search?q={query}"
latest_path: "/latest?page={page}"
selectors:
  row: "table.torrents tbody tr"
  title: "td.title a"
  magnet: "a[href^='magnet:?xt=']"
  size: "td.size"
  seeders: "td.seeders"
  leechers: "td.leechers"
```

---

## Key Environment Variables

| Variable | Default | Description |
| :--- | :--- | :--- |
| `TWS_PORT` | `9117` | HTTP listen port |
| `TWS_DATA_DIR` | `./data` | Directory for `state.json`, `history.db`, and `trackers/*.yaml` |
| `TWS_ENV` | `development` | Set to `production` to enforce strong secrets startup gate |
| `TWS_ADMIN_USER` / `TWS_ADMIN_PASSWORD` | `admin` / `admin` | Admin UI login credentials (strong password required in prod) |
| `TWS_MASTER_KEY` | *(dev fallback)* | 32+ char secret for AES-256-GCM encryption at rest |
| `TWS_PUBLIC_URL` | *(auto)* | External base URL behind reverse proxy (e.g. `https://tws.example.com`) |
| `TWS_COOKIE_SECURE` / `TWS_TRUST_PROXY` | `false` | Enable behind HTTPS reverse proxy; optionally restrict via `TWS_TRUSTED_PROXIES` |
| `TWS_CACHE_TTL_SECS` / `TWS_CACHE_MAX_MB` | `180` / `16` | Memory-weighted Moka search cache TTL and size limit |
| `TWS_SEARCH_DEADLINE_MS` | `15000` | Global search budget across trackers (auto-extended to ≥120s for gateway-backed trackers) |
| `TWS_FEED_INTERVAL_SECS` | `0` | Autonomous Feed Engine interval in seconds (`0` = on-demand only) |
| `TWS_AUTOTEST_ENABLED` / `TWS_AUTOTEST_INTERVAL_MINS` | `true` / `30` | Lightweight background tracker health check (`1` sample release/tracker, no history dump) |
| `TWS_TRUSTED_GATEWAY_URLS` | *(empty)* | Explicit comma-separated allowlist of internal transport gateway URLs |

See [`.env.example`](.env.example) for the full list.

---

## Security

OpenStream TWS follows **security-by-design** principles:
- **AES-256-GCM** encryption at rest for credentials, cookies, proxy URLs, gateway tokens, webhook secrets, and API keys.
- **SSRF & DNS rebinding protection** (`SafeDnsResolver`, per-hop redirect validation, explicit `TWS_TRUSTED_GATEWAY_URLS` allowlist).
- **Strict Admin UI hardening** (`HttpOnly; SameSite=Strict`, `X-CSRF-Token`, IP brute-force lockout, strict CSP, same-origin CORS).
- **Scoped API keys** (`search`, `download`, `read_trackers`) with `O(1)` SHA-256 verification and short-lived download grants.

See [SECURITY.md](SECURITY.md) for details and responsible disclosure.

---

## Documentation

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — System architecture, transport layer, and threat model
- [docs/API_ARCHITECTURE.md](docs/API_ARCHITECTURE.md) — Complete HTTP, SSE, Torznab, Prowlarr, MCP, and Admin API reference
- [docs/ROADMAP.md](docs/ROADMAP.md) — Completed milestones, resource budget, and future plans
- [docs/TRACKER_SETUP.md](docs/TRACKER_SETUP.md) — Initial tracker account import via Docker secrets
- [docs/CHANGELOG.md](docs/CHANGELOG.md) — Full version history
- [CONTRIBUTING.md](CONTRIBUTING.md) — Development workflow and PR checklist

---

## License

Released under the [MIT License](LICENSE).
