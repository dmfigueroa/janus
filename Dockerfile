# syntax=docker/dockerfile:1

FROM docker.io/library/rust:1.94.0-bookworm AS builder
WORKDIR /build

ENV CARGO_PROFILE_RELEASE_STRIP=true
ENV CARGO_INCREMENTAL=1

COPY Cargo.toml Cargo.lock build.rs ./
# Skip the stub layer compile when the persistent BuildKit target cache already
# holds compiled dependencies (e.g. Coolify deploys where injected build args,
# Cargo.toml bumps, or build.rs edits invalidate this layer).
RUN --mount=type=cache,id=janus-cargo-registry,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,id=janus-cargo-git,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,id=janus-v2-release-target,target=/var/cache/janus-target,sharing=locked \
    if [ ! -d /var/cache/janus-target/release/deps ]; then \
      mkdir -p src static/icons pwa \
      && echo 'fn main() {}' > src/main.rs \
      && echo '' > src/lib.rs \
      && echo '' > static/app.css \
      && printf 'stub' > static/icons/icon-192.png \
      && printf 'stub' > static/icons/icon-512.png \
      && printf '{"icons":[{"src":"__ICON_192_URL__"},{"src":"__ICON_512_URL__"}]}' > pwa/manifest.webmanifest \
      && printf 'const VERSION = "__PWA_VERSION__";\nconst PRECACHE_URLS = __PRECACHE_URLS__;\n' > pwa/service-worker.js \
      && cargo build --locked --release \
      && rm -rf src; \
    fi

COPY askama.toml tools/sync-docker-mtimes.py ./
COPY src ./src
COPY templates ./templates
COPY static ./static
COPY pwa ./pwa
# Restore mtimes of byte-identical sources so fresh git clones keep Cargo's
# incremental cache warm, while touching changed, added, or rolled-back files.
RUN --mount=type=cache,id=janus-cargo-registry,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,id=janus-cargo-git,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,id=janus-v2-release-target,target=/var/cache/janus-target,sharing=locked \
    if [ ! -d /var/cache/janus-target/release/deps ] && [ -d /build/target ]; then mkdir -p /var/cache/janus-target && cp -a /build/target/. /var/cache/janus-target/; fi \
    && python3 sync-docker-mtimes.py sync /var/cache/janus-target/.source-state /var/cache/janus-target/release/janus-v2 \
    && CARGO_TARGET_DIR=/var/cache/janus-target cargo build --locked --release \
    && test "$(stat -c %s /var/cache/janus-target/release/janus-v2)" -gt 1000000 \
    && python3 sync-docker-mtimes.py record /var/cache/janus-target/.source-state \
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
HEALTHCHECK --interval=5s --timeout=3s --start-period=2s CMD curl --fail --silent http://127.0.0.1:3001/health/live || exit 1
CMD ["janus-v2"]
