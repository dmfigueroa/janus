# Janus

Janus is a self-hosted anti-binge watchlist for movies, TV episodes, games, books, and comics.

You keep one watchlist per series or franchise. Watch Now rotates those lists so you do not watch one show straight through in a single sitting. After you mark an item watched or skip a turn, that watchlist moves to the back of the rotation. The next pick comes from a list that has waited longer. Lineups let you rotate across every list, only one media type, or a set you choose.

You host Janus yourself. It is one container and one SQLite file. The published image is `ghcr.io/dmfigueroa/janus`. The source is in this repository.

![Watch Now with a lineup picker and the current top pick](docs/screenshots/watch-now.png)

## How the rotation works

Watch Now is the home page. It shows the next unwatched item from the front of the rotation for the lineup you selected.

- **Mark watched** records the item and moves that watchlist to the back of the rotation.
- **Skip turn** moves the watchlist to the back and leaves the item unwatched.
- **Pause watchlist** removes the list from the rotation until you resume it. Resume restores its previous position.

You can undo a watch or skip from the notification that follows. Empty lists and fully watched lists leave the rotation on their own. They return when you add an unwatched item.

Automatic lineups group lists by the media type of their next item. Custom lineups hold the lists you pick. Every lineup shares the same rotation. Manage lineups on `/rotations`.

## Watchlists and search

Each watchlist is a timeline in release order or a custom order you set. A list can mix media types. You can edit an item's title, release date, or poster. You can merge lists on the watchlists page.

![Watchlists grid with progress and next items](docs/screenshots/watchlists.png)

Search uses TMDB for movies and TV, RAWG for games, Google Books for books, and ComicVine for comics. Adding a TV show or comic volume expands into episodes or issues. Without a provider key, that media type is unavailable. Custom items need no key.

| Variable               | Provider     | Media               |
| ---------------------- | ------------ | ------------------- |
| `TMDB_API_KEY`         | TMDB         | Movies and TV shows |
| `RAWG_API_KEY`         | RAWG         | Games               |
| `GOOGLE_BOOKS_API_KEY` | Google Books | Books               |
| `COMICVINE_API_KEY`    | ComicVine    | Comics              |

![Search page for provider titles](docs/screenshots/search.png)

The same binary serves an MCP server at `/mcp` and a progressive web app you can install from the browser. Pages still load from your server.

## Self-host Janus

> [!WARNING]
> Janus has no login. Anyone who reaches port `3001` can read and change your watchlists through the web UI and `/mcp`. Keep it on a private network, or put an authenticating proxy in front. [MCP authentication](docs/mcp.md) covers the Cloudflare Access setup the maintainer uses.

You need Docker or Podman on `linux/amd64`. The published image has no other architecture builds.

### Run the container

1. Start Janus with a named volume for the database.

   ```sh
   docker run -d --name janus \
   	--restart unless-stopped \
   	-p 127.0.0.1:3001:3001 \
   	-v janus-data:/app/storage \
   	-e DATABASE_URL=/app/storage/sqlite.db \
   	ghcr.io/dmfigueroa/janus:2
   ```

2. Open `http://127.0.0.1:3001`. Janus creates the database on first start. Watch Now stays empty until you add a watchlist.
3. Open `http://127.0.0.1:3001/health/ready`. A `200` response means the database is ready. `/health/live` only checks that the process answers HTTP.

The command publishes port `3001` on loopback only. Mount `/app/storage` as a directory. SQLite writes WAL and SHM files next to the database.

Image tags:

- `2` tracks the newest stable 2.x release.
- `2.x` or `2.x.y` pins a minor or patch.
- `latest` tracks `main`.

Pass provider keys with `-e`, for example `-e TMDB_API_KEY=your-key`.

### Compose or Coolify

`deploy/compose.yaml` is the maintainer Coolify stack. It expects external volume `h8gsos0k40kk8s8oo8o4ko0w-DB`, Traefik labels for `janus.dmfigueroa.com`, and `expose` with no host port. Change those before you use it on a new host. `deploy/compose.build.yaml` builds from this repository:

```sh
docker compose -f deploy/compose.yaml -f deploy/compose.build.yaml up --build
```

On Coolify, deploy `ghcr.io/dmfigueroa/janus:2` or `latest` on port `3001`. Mount storage at `/app/storage`. Set `DATABASE_URL=/app/storage/sqlite.db` and any provider keys. Put authentication in front of the hostname. When you update, change only the image tag. Keep the application, environment, port, and volume. A new volume starts an empty database. Changing this repository does not deploy the live Coolify app.

To build the image without Compose:

```sh
docker build -f Dockerfile -t janus:local .
```

### Updates

Pull the new image and recreate the container on the same volume. Janus migrates at startup. If a stored record fails validation, the migration stops and leaves your data. Copy the database directory before a major upgrade.

`.github/workflows/publish-v2.yml` publishes `latest` on relevant `main` changes. Stable `v2.x.y` tags publish `2.x.y`, `2.x`, `2`, and `latest`. Legacy `v2/2.x.y` tags publish only beta aliases and do not update `latest`. Generate notes with `bash tools/release-notes.sh v2`.

## Run from source

You need Rust 1.94 and a C compiler:

```sh
git clone https://github.com/dmfigueroa/janus.git
cd janus
DATABASE_URL=/absolute/path/to/janus.sqlite cargo run --manifest-path Cargo.toml --locked
```

Open `http://127.0.0.1:3001`. Set `JANUS_V2_BIND` to change the listen address.

## Stack

Janus is one Rust binary. Axum serves HTTP. Askama renders templates. SeaORM talks to SQLite. HTMX swaps page fragments. Production needs no Node. Node runs checks and test fixtures only.

## Documentation

- [MCP authentication and contracts](docs/mcp.md) covers Cloudflare Access and the MCP tools.
- The [application documentation](docs/application.md) covers routes, ownership, and tests.
- [CONTRIBUTING.md](CONTRIBUTING.md) sets coding standards.
- [CONTEXT.md](CONTEXT.md) defines rotation, lineup, and other domain terms.
- [static/vendor/README.md](static/vendor/README.md) lists vendored frontend dependencies.
- [AGENTS.md](AGENTS.md) holds rules for coding agents.
- Compose files live under [`deploy/`](deploy/).
