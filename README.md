# Janus

Janus is a self-hosted watchlist app for movies, TV episodes, games, books, and comics. You keep one watchlist for each series or franchise you follow, and Janus shows you what to watch next.

You run Janus on your own server. It is one container with one SQLite file, and the published image is `ghcr.io/dmfigueroa/janus`. The source lives in this repository.

![The Watch Now page, with the lineup picker and the top pick for the active lineup](docs/screenshots/watch-now.png)

## What Janus does

### Watch Now picks what is next

Watch Now is the home page. It reads the rotation, which orders your watchlists by how recently you watched or skipped them. The watchlist that has waited longest comes first.

For the active lineup, Watch Now shows a top pick and up to two more options. Each option is the next unwatched item of one watchlist. You act on an option in one of three ways:

- **Mark watched** marks the item as watched and moves its watchlist to the back of the rotation.
- **Skip turn** moves the watchlist to the back of the rotation and leaves the item unwatched.
- **Pause watchlist**, in the card menu, takes the watchlist out of the rotation. When you resume the watchlist, it returns to its previous position.

You can undo **Mark watched** and **Skip turn** from the notification that follows. A watchlist also leaves the rotation when it is empty or when you have watched every item. It returns when you add an unwatched item.

Lineups group watchlists on Watch Now. An automatic lineup groups watchlists by the media type of their next unwatched item, so one lineup shows only the watchlists whose next item is a movie. A custom lineup contains the watchlists that you select. All lineups share the one rotation. You manage lineups on the `/rotations` page.

### Each watchlist is a timeline

A watchlist keeps its items in one of two orders. In release order, Janus sorts the items by release date and groups them by year. In custom order, you drag the items into the sequence you want.

One watchlist can mix media types. A franchise watchlist can hold the movies, the episodes, and the comics in a single sequence. You can edit the title, release date, and poster image of any item. To combine two lists, select them on the watchlists page and merge them.

![The watchlists page, a grid of watchlists with progress and next items](docs/screenshots/watchlists.png)

### Search adds media from four providers

Search finds movies and TV shows on TMDB, games on RAWG, books on Google Books, and comics on ComicVine. When you add a TV show, Janus adds each episode as its own item. A comic volume expands into its issues in the same way. For media that no provider has, create a custom item.

| Variable               | Provider     | Search it enables   |
| ---------------------- | ------------ | ------------------- |
| `TMDB_API_KEY`         | TMDB         | Movies and TV shows |
| `RAWG_API_KEY`         | RAWG         | Games               |
| `GOOGLE_BOOKS_API_KEY` | Google Books | Books               |
| `COMICVINE_API_KEY`    | ComicVine    | Comics              |

All four keys are optional. Without a key, search reports that the media type is unavailable. Custom items need no key.

![The search page, where you discover titles from the media providers](docs/screenshots/search.png)

### MCP and installable app

An MCP server at `/mcp` lets an MCP client, such as an AI assistant, work on your watchlists. The client can search providers, add media, mark items watched, reorder items, merge watchlists, and manage lineups.

Janus is a progressive web app, so a browser can install it on a phone or a desktop. The installed app still loads every page from your server.

## Self-host Janus

> [!WARNING]
> Janus has no login of its own. Anyone who can reach port `3001` can read and change your watchlists, through the web UI and through `/mcp`. Keep Janus on a private network, or put it behind a proxy that authenticates each request. [MCP authentication](docs/mcp.md) describes the Cloudflare Access setup that the maintainer uses.

You need Docker or Podman on a `linux/amd64` host. The published image has no build for other architectures.

### Run the container

1. Start the container with a named volume for the database.

   ```sh
   docker run -d --name janus \
   	--restart unless-stopped \
   	-p 127.0.0.1:3001:3001 \
   	-v janus-data:/app/storage \
   	-e DATABASE_URL=/app/storage/sqlite.db \
   	ghcr.io/dmfigueroa/janus:2
   ```

2. Open `http://127.0.0.1:3001`. Janus creates and migrates the database on the first start, and Watch Now stays empty until you create a watchlist.
3. Open `http://127.0.0.1:3001/health/ready`. A `200` response means that the database is ready. `/health/live` reports only that the process answers HTTP.

The command publishes port `3001` on the loopback address only, so other machines cannot reach Janus until you route a proxy to it. Mount the whole `/app/storage` directory, not the file alone, because SQLite writes its WAL and SHM files next to the database.

Pick an image tag by how you want to receive updates:

- `2` follows the newest stable 2.x release.
- `2.x` or `2.x.y` pins a minor or patch release.
- `latest` follows the `main` branch and changes more often.

Pass provider keys with `-e`, for example `-e TMDB_API_KEY=your-key`.

### Use Compose or Coolify

`deploy/compose.yaml` is the Compose file for the maintainer's Coolify deployment. As written it expects an existing external volume named `h8gsos0k40kk8s8oo8o4ko0w-DB`, carries Traefik labels for `janus.dmfigueroa.com`, and uses `expose` with no host port mapping. Change the volume and the labels, and add a published port or a proxy, before you use the file on a new host. `deploy/compose.build.yaml` is an overlay that builds the image from this repository instead:

```sh
docker compose -f deploy/compose.yaml -f deploy/compose.build.yaml up --build
```

On Coolify, create an application from `ghcr.io/dmfigueroa/janus:2` (or `latest` if you want the tip of `main`) with these settings:

- Port `3001`.
- Persistent storage mounted at `/app/storage`.
- `DATABASE_URL=/app/storage/sqlite.db` and your provider keys as environment variables.
- Authentication in front of the hostname, because Janus has none of its own.

When you update, change only the image tag. Keep the existing application, environment, port, and volume. A new storage volume starts Janus with an empty database.

The [deployment guide](deploy/README.md) covers runtime configuration, storage, and image tags in full.

### Keep your data when you update

Your data is the SQLite file at `DATABASE_URL`. To update, pull the new image and recreate the container with the same volume. Janus runs pending migrations at startup. If a stored record fails validation, the migration stops and leaves your data in place. Copy the database directory before you upgrade to a new major version.

## Run Janus from source

You need Rust 1.94 and a C compiler. From a clone of this repository:

```sh
git clone https://github.com/dmfigueroa/janus.git
cd janus
DATABASE_URL=/absolute/path/to/janus.sqlite cargo run --manifest-path Cargo.toml --locked
```

Open `http://127.0.0.1:3001`. Janus creates the database file if it does not exist. The provider keys work the same way as in the container. Set `JANUS_V2_BIND` to listen on another address.

## How Janus is built

Janus is one Rust binary. Axum serves HTTP, Askama renders the HTML templates, SeaORM talks to SQLite, and HTMX swaps server-rendered HTML in the browser. The same binary serves the pages, the static assets, and the MCP server.

Production needs no Node runtime and no frontend build. Node runs only the development checks and the test fixtures.

## Documentation

- The [deployment guide](deploy/README.md) covers the container, runtime configuration, storage, and image publishing.
- [MCP authentication and contracts](docs/mcp.md) covers Cloudflare Access for `/mcp` and the rules of the MCP tools.
- The [application documentation](docs/application.md) covers routes, module ownership, checks, and tests.
- [CONTRIBUTING.md](CONTRIBUTING.md) sets the coding standards for changes.
- [CONTEXT.md](CONTEXT.md) defines the domain terms, such as rotation, lineup, and paused.
- [static/vendor/README.md](static/vendor/README.md) lists the vendored frontend dependencies.
- [AGENTS.md](AGENTS.md) holds the rules for coding agents that work in this repository.
