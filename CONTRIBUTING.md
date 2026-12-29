# Contributing to OpenStream TWS

Thank you for your interest in contributing to **OpenStream TWS**!

## Core Principles

- **Stay lightweight:** Preserve the single-binary Rust architecture (`~10 MB` binary, `< 25 MB` idle RAM, `0` mandatory external services like PostgreSQL, Redis, Node.js, or bundled Chromium).
- **Security by default:** Never weaken SSRF, CSRF, CSP, encryption-at-rest, or scoped API key checks. Never commit secrets, real cookies, or private infrastructure details.
- **API compatibility:** Keep Prowlarr API, Torznab XML, and TWS Native API v1 backward compatible.
- **Sync documentation:** Update `docs/CHANGELOG.md` (and `docs/*_ARCHITECTURE.md` when architecture/API changes) in the same PR.

## Local Development

Requirements:
- Rust stable toolchain (edition `2024`)
- C compiler (for bundled SQLite `rusqlite`)

```bash
# Run locally in development mode
cargo run

# Run linter (must pass with zero warnings)
cargo clippy --workspace --all-targets -- -D warnings

# Run full test suite (unit + integration + reliability)
cargo test --workspace --all-targets

# Verify Cargo.lock is up to date
cargo check --workspace --locked
```

## Adding a New Tracker

Before writing a Rust adapter, check whether a **declarative YAML adapter** is sufficient — see [`docs/declarative-tracker.example.yaml`](docs/declarative-tracker.example.yaml). Declarative adapters hot-reload from `<TWS_DATA_DIR>/trackers/*.yaml` without recompiling TWS.

If a built-in Rust adapter is needed:
1. Implement `TrackerAdapter` in `src/trackers/<slug>.rs` using `transport_get_html` / `transport_post_form_html`.
2. Add realistic HTML parsing unit tests in the same module.
3. Register the adapter in `src/trackers/mod.rs` and `src/storage.rs`.

## Pull Request Checklist

- [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes cleanly
- [ ] `cargo test --workspace --all-targets` passes cleanly
- [ ] `cargo check --workspace --locked` passes cleanly
- [ ] New behavior is covered by unit or integration tests
- [ ] `docs/CHANGELOG.md` (and relevant docs) are updated
