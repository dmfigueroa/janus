# Janus

Janus is a self-hosted media watchlist application for movies, TV episodes, games,
books and comics. It has release and custom timelines, provider search, configurable
Watch Now lineups and an MCP server.

The application is Rust, Axum, Askama, SeaORM and HTMX with SQLite. Source lives under `src/`, with `templates/`, `static/`, and `pwa/` at the
repository root. Node is used only for development checks and test fixtures.

## Run locally

Requires Rust 1.94 and a C compiler. From the repository root:

```sh
DATABASE_URL=/absolute/path/to/janus.sqlite cargo run --manifest-path Cargo.toml --locked
```

Open `http://127.0.0.1:3001`. A missing database is created and migrated at startup.
Set `TMDB_API_KEY`, `RAWG_API_KEY`, `COMICVINE_API_KEY` and `GOOGLE_BOOKS_API_KEY`
in the process environment to enable the corresponding providers.
`JANUS_V2_BIND` overrides the listen address.

## Develop and verify

Use the devcontainer described in [AGENTS.md](AGENTS.md). On the host, use the
pinned Node wrapper for JavaScript tooling:

```sh
bash tools/pinned-node.sh pnpm install --frozen-lockfile
bash tools/pinned-node.sh pnpm run lint
bash tools/pinned-node.sh pnpm run test:tooling
bash tools/pinned-node.sh pnpm test
bash tools/pinned-node.sh pnpm run test:v2:dom
bash tools/pinned-node.sh pnpm run build
```

`pnpm dev`, `pnpm build` and `pnpm test` target the Rust application.
See [application documentation](docs/application.md) for routes, module ownership and
browser tests, [CONTRIBUTING.md](CONTRIBUTING.md) for coding standards,
[deployment](deploy/README.md) for containers and [MCP](docs/mcp.md) for authentication.
