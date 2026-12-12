# Janus

Janus is a self-hosted watchlist that stops you from bingeing.

You have a list for each show, game, book, or comic you are working through. Watch Now offers the next item from the list that has waited longest. Watch it or skip it, and that list goes to the back. The next pick comes from somewhere else in your queue, so one franchise does not eat the whole evening. Group lists by media type, or build your own lineups.

Movies, TV, games, books, and comics live in the same app. Search pulls from TMDB, RAWG, Google Books, and ComicVine when you give it API keys. There is an MCP server at `/mcp` if you want an assistant on the same data.

![Watch Now](docs/screenshots/watch-now.png)

![My Lists](docs/screenshots/watchlists.png)

## Run it

Janus is one Docker image and one SQLite file. Image: `ghcr.io/dmfigueroa/janus` (tag `2` for the latest stable 2.x).

It has no login. Anyone who can reach the port can change your lists. Bind to localhost, or put a proxy with auth in front. See [docs/mcp.md](docs/mcp.md) for the Cloudflare Access setup used here.

```sh
docker run -d --name janus \
	--restart unless-stopped \
	-p 127.0.0.1:3001:3001 \
	-v janus-data:/app/storage \
	-e DATABASE_URL=/app/storage/sqlite.db \
	-e TMDB_API_KEY=your-key \
	ghcr.io/dmfigueroa/janus:2
```

Open [http://127.0.0.1:3001](http://127.0.0.1:3001). Mount the whole `/app/storage` directory so SQLite can write its sidecars. Leave out any provider key you do not have. `linux/amd64` only for now.

Compose samples: [`deploy/compose.yaml`](deploy/compose.yaml) (pull) and [`deploy/compose.build.yaml`](deploy/compose.build.yaml) (build from this repo).

From source, with Rust 1.94 and a C compiler:

```sh
DATABASE_URL=/absolute/path/to/janus.sqlite cargo run --manifest-path Cargo.toml --locked
```

## More

- [docs/application.md](docs/application.md) for routes and how the code is laid out
- [docs/mcp.md](docs/mcp.md) for MCP auth and tools
- [CONTRIBUTING.md](CONTRIBUTING.md) if you are changing the code
- [CONTEXT.md](CONTEXT.md) for the domain words: rotation, lineup, paused
