# Janus

Self-hosted watchlist for movies, TV episodes, games, books, and comics.

Each series or franchise gets its own watchlist. Watch Now shows the next unwatched item from the watchlist at the front of a shared rotation. Marking that item watched, or skipping the turn, moves the watchlist to the back. The next pick therefore comes from a different list. That interrupt is the product. Automatic lineups filter the rotation by the next item's media type. Custom lineups filter it to lists you select.

Search uses TMDB (movies and TV), RAWG (games), Google Books (books), and ComicVine (comics). Keys are optional (`TMDB_API_KEY`, `RAWG_API_KEY`, `GOOGLE_BOOKS_API_KEY`, `COMICVINE_API_KEY`). The process also serves MCP at `/mcp` and a progressive web app from `/`.

![Watch Now](docs/screenshots/watch-now.png)

![My Lists](docs/screenshots/watchlists.png)

## Install

Image: `ghcr.io/dmfigueroa/janus:2` (`linux/amd64`). Data is one SQLite database under a mounted directory.

Janus has no authentication. Anyone who can open the port can read and write your lists. Bind to loopback, or terminate TLS and auth on a reverse proxy. [docs/mcp.md](docs/mcp.md) documents a Cloudflare Access setup for `/mcp`.

```sh
docker run -d --name janus \
	--restart unless-stopped \
	-p 127.0.0.1:3001:3001 \
	-v janus-data:/app/storage \
	-e DATABASE_URL=/app/storage/sqlite.db \
	ghcr.io/dmfigueroa/janus:2
```

Then open `http://127.0.0.1:3001`. Mount `/app/storage` as a directory. Pass provider keys with `-e` when you have them.

Optional Compose files: [`deploy/compose.yaml`](deploy/compose.yaml) pulls the image. [`deploy/compose.build.yaml`](deploy/compose.build.yaml) builds from this tree.

From source (Rust 1.94, C compiler):

```sh
DATABASE_URL=/absolute/path/to/janus.sqlite cargo run --manifest-path Cargo.toml --locked
```

## Docs

- [docs/application.md](docs/application.md): routes and module layout
- [docs/mcp.md](docs/mcp.md): MCP auth and tools
- [CONTRIBUTING.md](CONTRIBUTING.md): coding standards
- [CONTEXT.md](CONTEXT.md): rotation, lineup, paused, and related terms
