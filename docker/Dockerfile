# Purpose: Build the relay binary and run it as a non-root user on Alpine.
# Caller: docker-compose.yaml (build context is the repository root) and CI images.
# Dependencies: Cargo workspace (Cargo.toml, Cargo.lock, apps/, packages/), C toolchain for aws-lc-sys.
# Main functions: Compile relay-server in the build stage, then copy only the binary into the runtime stage.
# Side effects: Exposes HTTP port 3000 and declares /data as a volume for the SQLite files.

FROM rust:1-alpine AS build
# jsonwebtoken uses the aws_lc_rs backend. aws-lc-sys builds with cc when pregenerated bindings
# exist, so cmake is not installed. Verify on a clean image before relying on this.
RUN apk add --no-cache musl-dev gcc
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY apps ./apps
COPY packages ./packages
ARG CARGO_BUILD_JOBS
# Registry and target/ live in BuildKit cache mounts, so a rebuild recompiles only changed crates.
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,target=/app/target,sharing=locked \
    if [ -n "$CARGO_BUILD_JOBS" ]; then export CARGO_BUILD_JOBS; else unset CARGO_BUILD_JOBS; fi \
 && cargo build --locked --release -p relay-server \
 && install -D target/release/relay /out/relay

FROM alpine:3
RUN apk add --no-cache ca-certificates \
 && adduser -S -D -u 1001 relay \
 && mkdir -p /data \
 && chown relay /data
COPY --from=build /out/relay /usr/local/bin/relay
USER relay
ENV RELAY_BIND=0.0.0.0:3000 \
    RELAY_DATA_DIR=/data
VOLUME /data
EXPOSE 3000
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
  CMD wget -qO- http://127.0.0.1:3000/health || exit 1
ENTRYPOINT ["/usr/local/bin/relay"]
