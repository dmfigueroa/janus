# Deployment

For what Janus is and a first-time self-host path, start with the
[root README](../README.md). This page covers the container image, Compose overlays,
runtime configuration, storage, and publishing.

Janus publishes the Rust application as `ghcr.io/dmfigueroa/janus:latest`.
The root `Dockerfile` builds from the repository root. The binary listens on port
`3001` and serves the application and MCP at `/` and `/mcp`.

```sh
docker build -f Dockerfile -t janus:local .
docker compose -f deploy/compose.yaml -f deploy/compose.build.yaml up --build
```

`compose.yaml` pulls the published image. The source-build overlay builds the same
application locally. For previews, replace the external database volume with a
disposable volume before starting the stack.

## Runtime configuration

- `DATABASE_URL` is the SQLite file path, set to `/app/storage/sqlite.db` in Compose.
- `JANUS_V2_BIND` defaults to `0.0.0.0:3001` in the image.
- `TMDB_API_KEY`, `COMICVINE_API_KEY`, `RAWG_API_KEY` and `GOOGLE_BOOKS_API_KEY`
  are optional provider credentials injected at runtime.

Mount the full database directory for SQLite WAL/SHM sidecars. Compose retains the
external volume `h8gsos0k40kk8s8oo8o4ko0w-DB`; a missing volume fails startup.
Preserve the existing Coolify application and storage. Removing repository V1 code
must not delete or recreate the application or its database.

Rust owns startup migrations, including adoption of existing databases using the
frozen baseline schema. Invalid existing records fail migration without deleting data.
`/health/live` checks liveness; `/health/ready` checks database readiness.
The proxy routes the whole hostname to Rust on port `3001`.
Authentication is provided by an external proxy. See [MCP authentication](../docs/mcp.md).

## Publishing

`.github/workflows/publish-v2.yml` publishes `latest` on relevant changes to `main`.
Stable releases use `v2.x.y` git tags and publish `2.x.y`, `2.x`, `2` and
`latest` image tags. Legacy `v2/2.x.y` tags publish only beta version aliases
(`2.x.y-beta`, `2.x-beta`, `2-beta`) and do not update `latest`. Generate notes with `bash tools/release-notes.sh v2`.
V1 images are no longer built or published.

Deploying requires updating the existing Coolify image to `latest` and preserving
its environment, port and volume. This repository change does not deploy live services.
