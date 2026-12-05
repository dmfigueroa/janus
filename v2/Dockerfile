# syntax=docker/dockerfile:1

# ---------------------------------------------------------------------------
# builder — compile the release binary. Dependency compilation is cached in a
# separate layer keyed only on the manifests, so source changes do not rebuild
# the (large) dependency graph.
# ---------------------------------------------------------------------------
FROM rust:1.94.0-bookworm AS builder
WORKDIR /build

# Strip symbols for a smaller binary. Set before the stub build so both cargo
# invocations share one profile and the dependency cache stays valid.
ENV CARGO_PROFILE_RELEASE_STRIP=true

# Build a stub crate first to compile and cache the full dependency graph.
COPY v2/Cargo.toml v2/Cargo.lock v2/build.rs ./
RUN mkdir -p src static/icons pwa \
  && echo 'fn main() {}' > src/main.rs \
  && echo '' > src/lib.rs \
  && echo '' > static/app.css \
  && printf 'stub' > static/icons/icon-192.png \
  && printf 'stub' > static/icons/icon-512.png \
  && printf '{"icons":[{"src":"__ICON_192_URL__"},{"src":"__ICON_512_URL__"}]}' > pwa/manifest.webmanifest \
  && printf 'const VERSION = "__PWA_VERSION__";\nconst PRECACHE_URLS = __PRECACHE_URLS__;\n' > pwa/service-worker.js \
  && cargo build --locked --release \
  && rm -rf src

# Copy the real sources. Templates, static assets and PWA inputs are embedded at compile time.
COPY v2/src ./src
COPY v2/templates ./templates
COPY v2/static ./static
COPY v2/pwa ./pwa
# Cargo compares source mtimes with the stub artifacts. Git checkout files can be older
# than the stub build, so touch the copied sources to force the application crate to
# rebuild while keeping dependency artifacts cached.
RUN find src templates static pwa -type f -exec touch {} + \
  && cargo build --locked --release \
  && test "$(stat -c %s target/release/janus-v2)" -gt 1000000

# ---------------------------------------------------------------------------
# runner — minimal image with only the binary and the healthcheck's curl.
# ---------------------------------------------------------------------------
FROM debian:bookworm-slim
# Debian package versions move with the base image tag, so pinning them here would
# break the build whenever bookworm-slim refreshes. The distro ships the security
# updates, and apt-get upgrade is intentionally not run.
# hadolint ignore=DL3008
RUN apt-get update \
  && apt-get install -y --no-install-recommends ca-certificates curl \
  && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY --from=builder /build/target/release/janus-v2 /usr/local/bin/janus-v2
ENV JANUS_V2_BIND=0.0.0.0:3001
EXPOSE 3001
# Liveness is separate from database compatibility readiness.
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s CMD curl --fail --silent http://127.0.0.1:3001/v2/health/live || exit 1
CMD ["janus-v2"]
