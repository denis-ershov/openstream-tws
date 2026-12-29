# Security Policy

## Supported Versions

| Version | Supported |
| --- | --- |
| `1.1.x` | Yes |
| `< 1.1.0` | No — please upgrade to the latest `1.1.x` release |

## Security Architecture Highlights

OpenStream TWS is designed for self-hosted production deployments with defense-in-depth defaults:

- **Production Startup Gate:** Refuses to start in production mode (`TWS_ENV=production` or `TWS_COOKIE_SECURE=true`) with weak/default `TWS_ADMIN_PASSWORD` or `TWS_MASTER_KEY`.
- **Secrets at Rest:** Tracker credentials, cookies, proxy URLs, gateway tokens, webhook secrets, and API keys are encrypted with **AES-256-GCM** in `state.json`.
- **SSRF & DNS Rebinding Protection:** Direct tracker requests use `SafeDnsResolver` (blocking loopback, RFC1918, link-local/metadata, CGNAT, and ULA) and per-hop redirect validation.
- **Explicit Gateway Trust:** External transport gateways are disabled by default and allowed only when explicitly listed in `TWS_TRUSTED_GATEWAY_URLS` (public hosts and mixed DNS responses are rejected).
- **Admin Hardening:** `HttpOnly; SameSite=Strict` cookies, mandatory `X-CSRF-Token`, IP login rate limiting (`5` attempts / `15` min) with `TWS_TRUSTED_PROXIES`, strict CSP without inline scripts/styles, and same-origin CORS by default.
- **Scoped API Keys & Signed Webhooks:** API keys are verified in `O(1)` via an in-memory SHA-256 index with granular scopes (`search`, `download`, `read_trackers`). Outgoing webhooks use `HMAC-SHA256` (`X-TWS-Signature-256`) and strict SSRF checks.

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for security vulnerabilities.

Instead, report vulnerabilities privately via [GitHub Security Advisories](https://github.com/denis-ershov/openstream-tws/security/advisories/new) with:

1. A clear description of the vulnerability and potential impact.
2. Minimal steps to reproduce (or a proof-of-concept request).
3. Affected version and deployment configuration.

We aim to acknowledge reports within **48 hours** and provide a fix or mitigation plan promptly.
