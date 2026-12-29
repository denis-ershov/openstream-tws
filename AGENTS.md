# OpenStream TWS — Project Instructions

## Project purpose

OpenStream TWS is an open-source, self-hosted indexer aggregation and search service written in Rust.

The project focuses on performance, reliability, interoperability, modularity, and low resource consumption.

Prowlarr and Jackett may be used as architectural and interoperability references.

## Networking subsystem

The networking subsystem must support:

- Asynchronous HTTP requests.
- Session lifecycle management.
- Secure cookie storage.
- Proxy configuration for authorized network access.
- HTTP response classification.
- Cloudflare Challenge detection.
- CAPTCHA detection.
- Rate-limit handling.
- Configurable timeouts and retry policies.
- User-assisted authentication and verification.
- Official API and authorized endpoint integrations.
- Structured diagnostics and observability.

## Challenge handling

- Treat challenge responses as explicit application states rather than generic networking failures.
- Distinguish authentication errors, access restrictions, rate limits, temporary failures, and challenge pages.
- Support documented verification workflows and authorized session management.
- Stop automated retries when an endpoint explicitly denies access.
- Use local fixtures and controlled environments to reproduce challenge-related behavior.
- Keep provider-specific behavior isolated behind well-defined interfaces.
- Browsers never run inside TWS: challenge-solving browsers stay behind the External
  Gateway contract (`request.get`/`request.post`, cookie + UA handoff), and only
  gateways listed in `TWS_TRUSTED_GATEWAY_URLS` may receive requests.
- A gateway homepage probe does not prove search, POST, authorization, or parsing;
  diagnostics report each stage independently.

## Research and development

- Investigate relevant open-source implementations.
- Compare architectural approaches and performance characteristics.
- Verify assumptions against documentation and reproducible tests.
- Prefer native Rust implementations where technically justified.
- Keep networking providers replaceable.
- Avoid unnecessary browser dependencies.
- Continue implementing independent components when external access restrictions prevent full integration testing.

## Documentation gate

- Every code/config change updates `docs/CHANGELOG.md` in the same commit.
- Changes to architecture, transport, storage, or public API also update the matching
  `docs/*_ARCHITECTURE.md` in the same commit; if none applies, state why in the changelog entry.

## Quality gates

Before completing changes:

- Run cargo fmt.
- Run cargo clippy.
- Run cargo test.
- Check for regressions.
- Document architectural decisions and known limitations.
