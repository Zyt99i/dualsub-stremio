# syntax=docker/dockerfile:1
FROM rust:1-slim-bookworm AS builder
WORKDIR /app
RUN apt-get update && apt-get install -y --no-install-recommends pkg-config && rm -rf /var/lib/apt/lists/*
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --release --locked

FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd -u 10001 -m -s /usr/sbin/nologin dualsub \
    && mkdir -p /data/cache \
    && chown -R dualsub:dualsub /data
COPY --from=builder /app/target/release/dualsub-stremio /usr/local/bin/dualsub-stremio
USER dualsub
WORKDIR /data
ENV DUALSUB_BIND_ADDRS=0.0.0.0:8891
ENV DUALSUB_CACHE_DIR=/data/cache
ENV DUALSUB_PREFS_PATH=/data/prefs.json
EXPOSE 8891
HEALTHCHECK --interval=30s --timeout=3s --retries=3 CMD ["/bin/sh", "-c", "exec 3<>/dev/tcp/127.0.0.1/8891 && printf 'GET /health HTTP/1.0\\r\\nHost: localhost\\r\\n\\r\\n' >&3 && grep -q ok <&3"]
ENTRYPOINT ["/usr/local/bin/dualsub-stremio"]
