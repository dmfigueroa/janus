# Deployment

Janus publishes one GHCR image, `ghcr.io/dmfigueroa/janus`, with independently versioned tags for the v1 and v2 builds:

| Component                                 | Dockerfile      | Channel tag | SemVer tags                                                 |
| ----------------------------------------- | --------------- | ----------- | ----------------------------------------------------------- |
| v1 (TanStack Start / Node, port `3000`)   | `Dockerfile`    | `latest`    | `1.x.y` from git tags `v1/1.x.y`                            |
| v2 (Rust / HTMX, port `3001`, public `/`) | `v2/Dockerfile` | `next`      | `2.x.y-beta` from git tags `v2/2.x.y` (beta suffix for now) |

GitHub Actions workflows [`.github/workflows/publish-v1.yml`](../.github/workflows/publish-v1.yml) and [`.github/workflows/publish-v2.yml`](../.github/workflows/publish-v2.yml) build and push on path-filtered pushes to `main`, on matching SemVer tags, and via `workflow_dispatch`. Every publish also tags `sha-v1-<short>` or `sha-v2-<short>`. PR CI still builds images without pushing (`ci.yml` / `v2.yml`) so a broken Dockerfile fails before merge.

Path filters (shared `.dockerignore` changes publish both):

- **v1:** `Dockerfile`, app manifests, `src/`, `public/`, `drizzle/`, `test/`, `tools/`, and related root build configs.
- **v2:** `v2/**`.

Both builds use the repository root as context and share the root `.dockerignore`:

```bash
docker build -f Dockerfile -t ghcr.io/dmfigueroa/janus:latest .
docker build -f v2/Dockerfile -t ghcr.io/dmfigueroa/janus:next .
```

Keep `v2/`, `test/`, and `tools/` in the context. Keep `v2/target` ignored.

## Pull-to-deploy

Production uses `deploy/compose.yaml`, which pulls channel tags (`janus:latest` for v1, `janus:next` for v2) with `pull_policy: always`. Coolify (or any self-host Compose) injects runtime environment variables; nothing application-secret is baked into the images.

Local or PR-preview **source builds** use the additive overlay:

```bash
docker compose -f deploy/compose.yaml -f deploy/compose.build.yaml up --build
```

## Runtime configuration (twelve-factor)

Inject at runtime. Do not add these as `ENV`/`ARG` defaults containing secrets in the Dockerfiles.

| Variable               | Service | Notes                                                                   |
| ---------------------- | ------- | ----------------------------------------------------------------------- |
| `DATABASE_URL`         | v1, v2  | Filesystem path to SQLite; Compose sets `/app/storage/sqlite.db`        |
| `TMDB_API_KEY`         | v1, v2  | Provider key (v2 search and additions)                                  |
| `COMICVINE_API_KEY`    | v1, v2  | Provider key (v2 search and additions; requests send `JanusApp/1.0`)    |
| `RAWG_API_KEY`         | v1, v2  | Provider key (v2 search and additions)                                  |
| `GOOGLE_BOOKS_API_KEY` | v1, v2  | Provider key (v2 search and additions)                                  |
| `SEED_ON_STARTUP`      | v1      | `true` only on disposable preview/demo volumes                          |
| `JANUS_V2_BIND`        | v2      | Defaults to `0.0.0.0:3001` in image; override if needed                 |
| `PORT`                 | v1      | Node listen port if the host overrides (image defaults to Nitro/`3000`) |

## Coexistence & Routing

Both containers mount the same SQLite storage directory at `/app/storage` (database file `/app/storage/sqlite.db`) so SQLite WAL/SHM sidecar files remain accessible to both processes:

- **V1 owns migrations:** On startup, v1 runs `.output/server/migrate.mjs`, optionally runs `.output/server/seed.mjs` (no-op unless `SEED_ON_STARTUP=true`), and starts the Node server. In Compose, `v2` waits for `v1` (`depends_on: v1: condition: service_healthy`) so migrations complete before v2 validates the schema or opens connections.
- **V2 validates compatibility without migrating:** V2 opens the existing SQLite file read-write (`create_if_missing(false)`, `read_only(false)`, `foreign_keys(true)`, `busy_timeout(5s)` in `v2/src/database/mod.rs`) and fails startup if the file is missing, fails `PRAGMA foreign_key_check`, or its schema/stored values do not match `v2/src/database/v1-schema.json`.
- **Two-phase orphan scrub for existing databases:** Before restarting v2 on an existing production database that may contain pre-existing orphaned rows, inspect and scrub orphans with `.output/server/scrub-orphans.mjs` (idempotent; runs `PRAGMA foreign_key_check` before and after):
  - Dry run (read-only): `node .output/server/scrub-orphans.mjs --database /app/storage/sqlite.db`
  - Apply cleanup: `node .output/server/scrub-orphans.mjs --database /app/storage/sqlite.db --apply`
- **Health checks:** v2 `/health/live` checks process liveness; `/health/ready` reports startup schema and compatibility validation. The app also permanently redirects legacy `/v2` and `/v2/*` bookmarks to the matching root paths.
- **Reverse proxy routing:** Route the public hostname to v2 on port `3001` for every path except `/v1` and `/v1/*`. Route `/v1` to v1 on port `3000` with `StripPrefix(/v1)` so the Node app still sees `/`, `/watchlists`, `/mcp`, and so on. `deploy/compose.yaml` encodes these Traefik labels for `janus.dmfigueroa.com`.
- **Authentication:** Janus expects an external authentication proxy (such as Cloudflare Access) in front of both web and MCP endpoints rather than managing application user accounts. See [`../docs/mcp.md`](../docs/mcp.md) for Managed OAuth setup.

`deploy/compose.yaml` mounts the production external volume `h8gsos0k40kk8s8oo8o4ko0w-DB` and configures Traefik labels for the root cutover on `janus.dmfigueroa.com`. Mount the full database directory and configure external volumes so a missing volume fails rather than silently initializing an empty database.

## Demo & Preview Seeding

`src/db/Seed.ts` seeds demo watchlists and items into an empty database. It is compiled to `.output/server/seed.mjs` in the v1 image and runs at container startup between `migrate.mjs` and `index.mjs`. It is a no-op unless `SEED_ON_STARTUP=true`.

To enable seeding in a preview or demo environment:

1. Set `SEED_ON_STARTUP=true` in the v1 container environment.
2. Mount a **disposable** database volume. Never point a seeded or preview instance at a production database.
3. Prefer source builds via `compose.build.yaml` or Coolify Dockerfile build mode so the preview matches the PR commit without waiting on GHCR channel tags.

Behavior:

- **Idempotent:** Skips seeding whenever the `watchlists` table already contains rows, so container restarts do not duplicate data.
- **Scope:** Seeds `watchlists` and `watchlist_items` only. The five system lineups are created lazily by `src/features/lineups/manage/LineupConfiguration.server.ts` on first read.
- **Demo data:** Seeds four watchlists — Marvel Cinematic Universe, Star Wars, Anime & Manga (release order), and Reading List (custom order) — with empty poster paths so no external provider API keys are required.

Local run against a disposable database:

```bash
SEED_ON_STARTUP=true DATABASE_URL=/tmp/janus-preview.sqlite pnpm run migrate
SEED_ON_STARTUP=true DATABASE_URL=/tmp/janus-preview.sqlite pnpm run seed
```

## Coolify dashboard steps (manual)

These cannot be applied from the repo alone. David (or whoever operates Coolify) should:

1. **Production app, switch to pull-to-deploy.** For the existing Janus Coolify application that uses `deploy/compose.yaml`, change each service from Dockerfile `build:` mode to Docker Image mode pointing at `ghcr.io/dmfigueroa/janus:latest` (v1) and `ghcr.io/dmfigueroa/janus:next` (v2). Redeploying the updated compose file alone also switches services to `image:` pull.
2. **GHCR authentication.** If the packages are private, add a GHCR pull credential (PAT or deploy token with `read:packages`) on Coolify or the host so pulls succeed. Public packages need no auth for pull.
3. **Keep runtime env.** Confirm `DATABASE_URL`, provider API keys, and optional `SEED_ON_STARTUP` and `JANUS_V2_BIND` remain set on the Coolify service environment, not in the image.
4. **Preserve coexistence.** Do not change the external volume name `h8gsos0k40kk8s8oo8o4ko0w-DB` unless you are intentionally migrating hosts.
5. **Root cutover Traefik (required once this compose lands).** Confirm Coolify is not also attaching a catch-all Host router that still sends `/` to v1. After deploy, the compose labels should make v2 the default Host target (`!PathPrefix(/v1)`) and v1 available only under `/v1` with StripPrefix. If Coolify UI domain settings fight the labels, disable the conflicting UI domain assignment and rely on the compose routers, or recreate the same rules in Coolify's proxy UI.
6. **MCP and PWA after cutover.** Point MCP clients at `/mcp` (v2). Use `/v1/mcp` only when you intentionally need the legacy Node MCP behind StripPrefix. Reinstall any installed PWA: v2 now owns `/` scope; old `/v2/`-scoped installs will not update in place.
7. **PR previews.** Leave preview applications on Dockerfile source-build mode. Use `compose.build.yaml` or Coolify build-from-PR. Give each preview its own disposable storage volume and set `SEED_ON_STARTUP=true` only there.
8. **Cutting a SemVer release.** Tag and push `v1/1.x.y` or `v2/2.x.y` on `main` after the path-filtered publish commit. Generate the GitHub Release body with `bash tools/release-notes.sh` (see below). The matching workflow pushes SemVer image tags (`1.x.y` or `2.x.y-beta`) alongside the channel tag. Re-run `workflow_dispatch` on the publish workflow if a tag push needs a manual retry.

### v1 under `/v1` caveat

StripPrefix makes v1's Node server see root paths, but absolute links and asset URLs rendered by the TanStack app still point at `/…` on the public hostname. Those requests hit v2 unless you keep a separate legacy hostname for v1. Prefer `/v1` for emergency MCP/API access and migrations; use a dedicated `v1.` hostname in Coolify if you need a fully working v1 UI after cutover.

## Cutting releases

```bash
# After the desired commit is on main:
git tag v1/1.2.3
git push origin v1/1.2.3
# → ghcr.io/dmfigueroa/janus:1.2.3 and :latest

git tag v2/2.0.0
git push origin v2/2.0.0
# → ghcr.io/dmfigueroa/janus:2.0.0-beta and :next
```

Channel tags move on every successful path-filtered publish to `main` and on SemVer tag publishes. Pin production to a SemVer digest in Coolify if you need a freeze. Otherwise `latest` and `next` track `main`.

## Release notes (dual SemVer lines)

Janus keeps **two independent SemVer lines** on one GHCR image. Changelogs follow the same split: path-filtered notes since the previous tag on that line only.

| Line | Git tag    | Image tags           | Notes command                    |
| ---- | ---------- | -------------------- | -------------------------------- |
| v1   | `v1/1.x.y` | `1.x.y`, `latest`    | `bash tools/release-notes.sh v1` |
| v2   | `v2/2.x.y` | `2.x.y-beta`, `next` | `bash tools/release-notes.sh v2` |

Requires [git-cliff](https://git-cliff.org) (or Docker image `orhunp/git-cliff:2.8.0`). Config: [`cliff.toml`](../cliff.toml). Script: [`tools/release-notes.sh`](../tools/release-notes.sh).

**Commit messages.** Keep conventional commits (`type(scope): summary`). Prefer scopes that name the surface (`v2`, `watchlists`, `providers`, `deploy`). Put the user-visible change in the subject. One logical change per commit.

**Push the tag first, then create the GitHub Release** (publish workflows fire from the tag push; `gh release create` must see the remote tag or it will invent one from `main`):

```bash
# Preview unreleased notes for a line (since previous same-line ancestor tag .. HEAD):
bash tools/release-notes.sh v1
bash tools/release-notes.sh v2

# Cut v1 1.2.3 with notes since the prior v1/* tag (example):
git tag v1/1.2.3
git push origin v1/1.2.3
bash tools/release-notes.sh v1 v1/1.2.3 | gh release create v1/1.2.3 --verify-tag --notes-file -

# Cut v2 2.1.0 → image 2.1.0-beta (prerelease):
git tag v2/2.1.0
git push origin v2/2.1.0
bash tools/release-notes.sh v2 v2/2.1.0 | gh release create v2/2.1.0 --prerelease --verify-tag --notes-file -
```

Do not tag `v2/2.x.y-beta` as the git tag: the publish workflow already appends `-beta` to the image tag.

v1 and v2 version numbers do not need to stay in lockstep. Bump only the line whose paths changed.
