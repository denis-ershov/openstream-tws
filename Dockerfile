# syntax=docker/dockerfile:1

FROM rust:1-bookworm AS builder
WORKDIR /app

COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY src ./src
COPY ui ./ui

RUN cargo build --release --locked

FROM debian:bookworm-slim AS runtime
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl && rm -rf /var/lib/apt/lists/*
RUN useradd -m -u 1000 tws

WORKDIR /app
COPY --from=builder /app/target/release/openstream-tws /usr/local/bin/openstream-tws
RUN mkdir -p /data && chown -R tws:tws /data

USER tws
ENV TWS_HOST=0.0.0.0 \
    TWS_PORT=9117 \
    TWS_DATA_DIR=/data \
    TWS_LOG_LEVEL=info

EXPOSE 9117
VOLUME ["/data"]

HEALTHCHECK --interval=30s --timeout=5s --retries=3 \
  CMD ["/usr/local/bin/openstream-tws", "--healthcheck"]

ENTRYPOINT ["/usr/local/bin/openstream-tws"]
