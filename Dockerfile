# syntax=docker/dockerfile:1

FROM docker.io/library/rust:1.94.0-bookworm AS builder
WORKDIR /build

ENV CARGO_PROFILE_RELEASE_STRIP=true
ENV CARGO_INCREMENTAL=1

COPY Cargo.toml Cargo.lock build.rs ./
RUN --mount=type=cache,id=janus-cargo-registry,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,id=janus-cargo-git,target=/usr/local/cargo/git,sharing=locked \
    mkdir -p src static/icons pwa \
    && echo 'fn main() {}' > src/main.rs \
    && echo '' > src/lib.rs \
    && echo '' > static/app.css \
    && printf 'stub' > static/icons/icon-192.png \
    && printf 'stub' > static/icons/icon-512.png \
    && printf '{"icons":[{"src":"__ICON_192_URL__"},{"src":"__ICON_512_URL__"}]}' > pwa/manifest.webmanifest \
    && printf 'const VERSION = "__PWA_VERSION__";\nconst PRECACHE_URLS = __PRECACHE_URLS__;\n' > pwa/service-worker.js \
    && cargo build --locked --release \
    && rm -rf src

COPY askama.toml ./
COPY src ./src
COPY templates ./templates
COPY static ./static
COPY pwa ./pwa
# Cargo compares source mtimes with the stub artifacts. Git checkout files can be older
# than the stub build, so touch the copied sources to force the application crate to
# rebuild while keeping dependency artifacts cached.
RUN --mount=type=cache,id=janus-cargo-registry,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,id=janus-cargo-git,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,id=janus-v2-release-target,target=/var/cache/janus-target,sharing=locked \
    find src templates static pwa -type f -exec touch {} + \
    && if [ ! -d /var/cache/janus-target/release ]; then mkdir -p /var/cache/janus-target && cp -a /build/target/. /var/cache/janus-target/; fi \
    && CARGO_TARGET_DIR=/var/cache/janus-target cargo build --locked --release \
    && test "$(stat -c %s /var/cache/janus-target/release/janus-v2)" -gt 1000000 \
    && cp /var/cache/janus-target/release/janus-v2 /build/janus-v2

FROM docker.io/library/debian:bookworm-slim
# hadolint ignore=DL3008
RUN apt-get update \
  && apt-get install -y --no-install-recommends ca-certificates curl \
  && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY --from=builder /build/janus-v2 /usr/local/bin/janus-v2
ENV JANUS_V2_BIND=0.0.0.0:3001
EXPOSE 3001
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s CMD curl --fail --silent http://127.0.0.1:3001/health/live || exit 1
CMD ["janus-v2"]
