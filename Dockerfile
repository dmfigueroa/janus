# syntax=docker/dockerfile:1

FROM docker.io/library/rust:1.94.0-slim-bookworm AS builder
WORKDIR /build

# Use glibc rustc (much faster allocator than musl rustc) while cross-compiling
# a static musl binary for the scratch runtime image.
# hadolint ignore=DL3008
RUN apt-get update \
    && apt-get install -y --no-install-recommends musl-tools python3 \
    && rm -rf /var/lib/apt/lists/* \
    && rustup target add "$(uname -m)-unknown-linux-musl"

ARG CARGO_PROFILE=release
ENV CARGO_PROFILE=${CARGO_PROFILE}
ENV CARGO_INCREMENTAL=1
ENV CC_x86_64_unknown_linux_musl=musl-gcc
ENV CC_aarch64_unknown_linux_musl=musl-gcc

COPY Cargo.toml Cargo.lock build.rs ./
COPY xtask/Cargo.toml ./xtask/Cargo.toml
# Keep xtask's manifest satisfiable without copying xtask sources into the build
# context; default-members = ["."] ensures xtask dependencies never compile here.
RUN mkdir -p xtask/src && printf 'fn main() {}\n' > xtask/src/main.rs
# Skip the stub layer compile when the persistent BuildKit target cache already
# holds compiled dependencies (e.g. Coolify deploys where injected build args,
# Cargo.toml bumps, or build.rs edits invalidate this layer).
RUN --mount=type=cache,id=janus-cargo-registry,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,id=janus-cargo-git,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,id=janus-v2-musl-glibc-target,target=/var/cache/janus-target,sharing=locked \
    target_triple="$(uname -m)-unknown-linux-musl" \
    && if [ ! -d "/var/cache/janus-target/${target_triple}/${CARGO_PROFILE}/deps" ]; then \
      mkdir -p src static/icons pwa \
      && echo 'fn main() {}' > src/main.rs \
      && echo '' > src/lib.rs \
      && echo '' > static/app.css \
      && printf 'stub' > static/icons/icon-192.png \
      && printf 'stub' > static/icons/icon-512.png \
      && printf '{"icons":[{"src":"__ICON_192_URL__"},{"src":"__ICON_512_URL__"}]}' > pwa/manifest.webmanifest \
      && printf 'const VERSION = "__PWA_VERSION__";\nconst PRECACHE_URLS = __PRECACHE_URLS__;\n' > pwa/service-worker.js \
      && cargo build --locked --profile "${CARGO_PROFILE}" --target "${target_triple}" \
      && rm -rf src; \
    fi

COPY --link askama.toml tools/sync-docker-mtimes.py ./
COPY --link src ./src
COPY --link templates ./templates
COPY --link static ./static
COPY --link pwa ./pwa
# Skip Cargo when tracked sources and toolchain match the cached binary, and
# restore unchanged mtimes so fresh git clones keep incremental compiles warm.
RUN --mount=type=cache,id=janus-cargo-registry,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,id=janus-cargo-git,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,id=janus-v2-musl-glibc-target,target=/var/cache/janus-target,sharing=locked \
    target_triple="$(uname -m)-unknown-linux-musl" \
    && if [ ! -d "/var/cache/janus-target/${target_triple}/${CARGO_PROFILE}/deps" ] && [ -d /build/target ]; then mkdir -p /var/cache/janus-target && cp -a /build/target/. /var/cache/janus-target/; fi \
    && CARGO_TARGET_DIR=/var/cache/janus-target python3 sync-docker-mtimes.py build "/var/cache/janus-target/.source-state-${CARGO_PROFILE}" "/var/cache/janus-target/${target_triple}/${CARGO_PROFILE}/janus-v2" -- cargo build --locked --profile "${CARGO_PROFILE}" --target "${target_triple}" \
    && cp "/var/cache/janus-target/${target_triple}/${CARGO_PROFILE}/janus-v2" /build/janus-v2 \
    && mkdir -p /rootfs/app/storage /rootfs/tmp \
    && chmod 1777 /rootfs/tmp

FROM scratch AS runtime
COPY --link --from=builder /rootfs /
COPY --link --from=builder /build/janus-v2 /usr/local/bin/janus-v2
WORKDIR /app
ENV JANUS_V2_BIND=0.0.0.0:3001
EXPOSE 3001
HEALTHCHECK --interval=2s --timeout=2s --start-period=1s CMD ["/usr/local/bin/janus-v2", "--healthcheck"]
CMD ["/usr/local/bin/janus-v2"]
