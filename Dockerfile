# syntax=docker/dockerfile:1

FROM rust:1-bookworm AS builder
WORKDIR /app

COPY Cargo.toml Cargo.lock build.rs ./
COPY api ./api
COPY src ./src

ENV TINYASR_MODEL_CACHE_DIR=/var/cache/tinyasr-models

RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/app/target \
    --mount=type=cache,target=/var/cache/tinyasr-models \
    cargo build --release --locked --bin tinyasr-server \
    && cp /app/target/release/tinyasr-server /tinyasr-server \
    && strip /tinyasr-server

FROM gcr.io/distroless/cc-debian12:nonroot AS runtime

COPY --from=builder /tinyasr-server /usr/local/bin/tinyasr-server

USER 65532:65532
ENV HOST=0.0.0.0 PORT=3000
EXPOSE 3000

HEALTHCHECK --interval=30s --timeout=5s --start-period=15s --retries=3 \
    CMD ["/usr/local/bin/tinyasr-server", "healthcheck"]

ENTRYPOINT ["/usr/local/bin/tinyasr-server"]
