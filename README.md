# Janus

Janus is a self-hosted app for following several franchises at once. It keeps track of where you left off in each one and rotates through them to help you avoid binge-watching.

Say you're working your way through Star Trek and Doctor Who. You finish an episode of Star Trek and mark it watched. The next time you open **Watch Now**, Doctor Who is first. When it's Star Trek's turn again, Janus shows you the next episode.

![Watch Now shows the next item in each watchlist and lets you mark it watched or skip a turn](docs/screenshots/watch-now.png)

## How lineups help you choose

Sometimes you know you're in the mood for a movie, but you don't want to go through everything you've saved. Open the movie lineup and Janus shows you the franchises that have a movie up next, in rotation order.

You can also make your own lineup. For example, put the series you watch with your partner in a "Date night" lineup. When you sit down together, the first suggestion is whichever series has waited longest for its turn. If neither of you feels like watching it, **Skip turn** moves it to the back without marking the episode watched.

All lineups share the same rotation. Skipping Star Trek in the "Date night" lineup also moves it back in your main rotation.

## What goes in a watchlist?

A watchlist can cover a whole franchise. You can put the Star Trek films between episodes of the TV shows, follow release order, or arrange everything in your own order. You can include books, comics and games in the same list.

![My Lists shows your watchlists and how far you've got through each one](docs/screenshots/watchlists.png)

## Self-host Janus

Run the published Linux AMD64 image with Docker, then open [Janus](http://127.0.0.1:3001).

```sh
docker run -d --name janus \
  --restart unless-stopped \
  -p 127.0.0.1:3001:3001 \
  -v janus-data:/app/storage \
  -e DATABASE_URL=/app/storage/sqlite.db \
  ghcr.io/dmfigueroa/janus:2
```

Docker keeps the SQLite database in the `janus-data` volume. Reuse that volume when you replace the container.

> [!IMPORTANT]
> Janus has no built-in sign-in. Anyone who can reach it can change your lists. The command above limits access to this computer. To use Janus over the internet, put it behind a reverse proxy with HTTPS and authentication.

### Try your first rotation

1. Open [My Lists](http://127.0.0.1:3001/watchlists) and create a watchlist for each of two series.
2. In [Search](http://127.0.0.1:3001/search), look up a title and add a couple of episodes to each list. You can use **Create Custom Item** without any API keys.
3. Go back to [Watch Now](http://127.0.0.1:3001) and skip the first series. The other one moves up.
4. In [Manage Lineups](http://127.0.0.1:3001/rotations), choose which lineups appear on Watch Now or create your own.

### Search providers

To look up titles, pass the keys for the catalogs you use to Docker. For example, add `-e TMDB_API_KEY` before the image name to use a key you've exported in your shell.

| Catalog      | Media         | Environment variable   |
| ------------ | ------------- | ---------------------- |
| TMDB         | Movies and TV | `TMDB_API_KEY`         |
| RAWG         | Games         | `RAWG_API_KEY`         |
| Google Books | Books         | `GOOGLE_BOOKS_API_KEY` |
| Comic Vine   | Comics        | `COMICVINE_API_KEY`    |

### Other ways to run Janus

[Docker Compose](deploy/compose.yaml) pulls the published image. Add the [build override](deploy/compose.build.yaml) to build it locally.

The [developer guide](docs/application.md) covers running Janus from source and testing changes. See the [MCP guide](docs/mcp.md) to connect an assistant to your lists.
