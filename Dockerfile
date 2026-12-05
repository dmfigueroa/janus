# syntax=docker/dockerfile:1

# Node 24 with the native toolchain needed to install the better-sqlite3 addon.
# Prepare pnpm in base so deps / builder / prod-deps inherit it and do not
# re-download via Corepack on every uncached stage (Coolify preview flakes).
FROM node:24.18.0-bookworm AS base
RUN corepack enable \
  && corepack prepare pnpm@10.34.9 --activate

# ---------------------------------------------------------------------------
# deps — install the full dependency tree once. This layer is keyed only on the
# manifests, so it stays cached until package.json / pnpm-lock.yaml change.
# ---------------------------------------------------------------------------
FROM base AS deps
WORKDIR /app
COPY package.json pnpm-lock.yaml ./
# Keep the default isolated linker for the build graph. Hoisting here can flatten
# mismatched TanStack copies and break Nitro's SSR bundle imports.
RUN --mount=type=cache,id=pnpm-store,target=/root/.local/share/pnpm/store \
  pnpm pkg delete scripts.prepare \
  && pnpm install --frozen-lockfile

# ---------------------------------------------------------------------------
# builder — build the Nitro node-server output plus standalone migration/seed
# scripts. Keyed on source after deps, so code edits reuse the cached deps layer.
# ---------------------------------------------------------------------------
FROM base AS builder
WORKDIR /app
COPY --from=deps /app/node_modules ./node_modules
COPY . .
ARG JANUS_V1_PUBLIC_BASE=/v1
ENV JANUS_V1_PUBLIC_BASE=$JANUS_V1_PUBLIC_BASE
ENV NITRO_PRESET=node-server
RUN pnpm run build
# Compile migration, seed, and orphan-scrub scripts using esbuild.
RUN pnpm exec esbuild src/db/Migrate.ts --bundle --platform=node --format=esm --outfile=.output/server/migrate.mjs --external:better-sqlite3 --external:drizzle-orm \
  && pnpm exec esbuild src/db/Seed.ts --bundle --platform=node --format=esm --outfile=.output/server/seed.mjs --external:better-sqlite3 --external:drizzle-orm \
  && pnpm exec esbuild src/db/ScrubOrphans.ts --bundle --platform=node --format=esm --outfile=.output/server/scrub-orphans.mjs --external:better-sqlite3 --external:drizzle-orm

# ---------------------------------------------------------------------------
# prod-deps — install only the runtime packages the bundled server and the
# migration/seed scripts import. React, Chakra, TanStack, etc. are already
# bundled by Vite/Nitro and must not bloat the runtime image.
# ---------------------------------------------------------------------------
FROM base AS prod-deps
WORKDIR /app
COPY tools/runtime/package.json tools/runtime/pnpm-lock.yaml ./
RUN --mount=type=cache,id=pnpm-store,target=/root/.local/share/pnpm/store \
  printf 'node-linker=hoisted\n' > .npmrc \
  && pnpm install --prod --frozen-lockfile

# ---------------------------------------------------------------------------
# runner — slim image with only the compiled output, migrations, and minimal
# runtime dependencies.
# ---------------------------------------------------------------------------
FROM node:24.18.0-bookworm-slim AS runner
WORKDIR /app

ENV NODE_ENV=production

COPY --from=builder /app/.output .output
COPY --from=builder /app/package.json .
COPY --from=prod-deps /app/node_modules .output/server/node_modules
COPY drizzle drizzle
# Ensured in case a deployment runs without the storage volume mounted.
RUN mkdir -p /app/storage

EXPOSE 3000

# Run migrations, then seed (no-op unless SEED_ON_STARTUP=true), then start server
CMD ["sh", "-c", "node .output/server/migrate.mjs && node .output/server/seed.mjs && node .output/server/index.mjs"]
