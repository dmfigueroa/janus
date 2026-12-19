# Janus application

One Rust crate serves HTML, local assets and MCP. Dialog and layout values use
[browser-ready Open Props tokens](https://open-props.style/) served from `static/vendor`.
Requires Rust 1.94.0 and a native C compiler.
Production needs no Node runtime or frontend build.

```sh
DATABASE_URL=/absolute/path/to/existing/sqlite.db cargo run --locked
cargo check --locked
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release
```

Tests require root `pnpm install --frozen-lockfile` under a supported Node version because some
fixture helpers still seed rows through Node. Schema creation uses the v2 SeaORM migrator
(`open_database`). From the repository root, `pnpm run test:v2` runs `cargo test --locked`
under the `.tool-versions` Node (through `tools/pinned-node.sh`), so fixture helpers find that
Node on `PATH` and need no manual `JANUS_TEST_NODE`; extra arguments are appended to the cargo
command. Set `JANUS_TEST_NODE` yourself to override that choice, and point it at the same Node
(`bash tools/pinned-node.sh node -p process.execPath`). Node is a test fixture dependency only.
Rust integration tests live as modules under `tests/integration/` and compile into one binary via
`tests/integration/main.rs`. `.cargo/config.toml` shares Cargo intermediate artifacts across git
worktrees in `{cargo-cache-home}/build/janus` while keeping each worktree's uplifted binary in
`target/debug/janus-v2`; CI overrides `CARGO_BUILD_BUILD_DIR=target` for `Swatinem/rust-cache`,
and `[profile.dev]` sets `debug = 0` (override with `CARGO_PROFILE_DEV_DEBUG=2` when a debugger
needs DWARF info).

`JANUS_V2_BIND` defaults to `127.0.0.1:3001`. `DATABASE_URL` is a required filesystem path,
Missing files are created and baselined. Incompatible schema and unsupported stored
values fail migration. The connection supports create, update and reorder writes, enforces
`foreign_keys = ON`, and leaves journal mode unchanged. The constraint migration atomically
rebuilds the application tables, preserving rows, indexes, defaults, and autoincrement sequences.
Table CHECK constraints reject invalid scalar values; INSERT/UPDATE triggers enforce authors
as JSON arrays of strings. Existing invalid rows abort the migration without deleting data.
Startup runs pending migrations without rescanning every stored row. Setting `SEED_ON_STARTUP=true` seeds an empty database with preview watchlists on startup and skips when any watchlist already exists.
The pool has at most two connections, a five-second connect/acquire timeout and five-second
SQLite busy timeout. V2 owns migrations via `sea-orm-migration` and runs queries through SeaORM
entities and `sea_query` builders (keeping raw SQL for the frozen `baseline.sql` DDL and
authors triggers: SQLite CHECK constraints forbid subqueries, and sea-query has no trigger builder). The database directory must be mounted, including WAL/SHM sidecars.

Watchlist records and items reuse SeaORM entity models. Media types, item order modes, lineup
kinds, and system keys are active enums; authors use a typed JSON collection. SQLite aggregate
columns remain `i64`; SeaORM count and affected-row results remain `u64` through their feature
and presentation contracts.

- `/`: Watch Now when the database is ready, showing enabled, eligible lineups in configured rank order as searchable stacks of up to three covers. The lineup-picker module filters rendered names locally. Selecting a stack opens three equal choices with watchlist links, Watched and Skip actions, a collapsible upcoming queue, and custom lineup links. A sole lineup opens directly. HTMX pushes `?lineup=` and preserves selection across watch, skip, and undo. All lineups returns to the stacks and Customize opens `/rotations`. A watchlist that took a turn within the last 24 hours is cooling down and is not eligible in any lineup; Home still lists it. Create and merge-to-new stamp an entry position at the back of the rotation without cooling down, so new lists are immediately eligible until their first watch or skip. The smoke page remains only when no database is configured.
- `/rotations`: Manage Lineups page for creating, editing, enabling/disabling, deleting, and reordering automatic and custom lineups (`GET/POST /rotations`, `GET /rotations/new`, `POST /rotations/enable`, `POST /rotations/reorder`, `GET/POST /rotations/custom/{id}/edit`, `GET/POST /rotations/custom/{id}/delete`) with pointer, keyboard, and arrow controls, live status announcements, and failed-save reconciliation.
- `/rotations/custom/{id}`: custom lineup detail showing all eligible (not cooling-down) members in global recency order with `Edit lineup` dialog and HTMX card rotation, pause, skip, and undo (`404` for system, non-positive, or missing IDs).
- `/static/*`: every embedded static file is hashed with SHA-256 at build time and
  exposes a generated `*_URL` constant (`APP_CSS_URL`, `APP_JS_URL`, `PWA_JS_URL`, ...).
  Templates reference those constants, so a URL changes exactly when its bytes do. The
  current version is served as immutable; any other version revalidates against its ETag, so
  an old cached copy cannot pair with new markup. Files without a browser content type are
  left out of the binary and are not served. HTML responses are the deploy's unversioned
  entry point, so every GET page and fragment is served `Cache-Control: no-cache` with a
  content ETag and answers a matching `If-None-Match` with `304`.
- `/manifest.webmanifest` and `/sw.js`: build-derived PWA install and update assets.
  The manifest keeps v1's name, standalone display, `lang`, pink theme, dark background and
  icons while moving `start_url` and `scope` to `/`. The worker precaches only this
  build's content-addressed `/static/*` URLs under a `janus-v2-*` cache, leaves pages and
  fragments network-only, and never introduces offline writes. `static/pwa.js` registers
  it under the `/` scope, shows a persistent `Update available` status for a waiting
  worker, and reloads after `SKIP_WAITING`. Janus owns the root service-worker scope.
- `/watchlists`: v1-style home grid with covers, progress, next item, paused dates,
  lifecycle sections, Unicode name search and continuation pages. Search swaps only the grid
  through HTMX and keeps the URL in sync. Create tile and mobile button open the native dialog.
  `POST /watchlists` creates through the shared operation; HTMX swaps the refreshed grid,
  while JSON callers receive the structured result. `Merge lists` selects cards without
  leaving the grid. `GET /watchlists/merge` loads the confirmation dialog and
  `POST /watchlists/merge` runs the shared merge; HTML success exits selection and
  refreshes the grid, while JSON callers receive the structured result.
- `/watchlists/{id}`: existing items in release/custom order, text filtering, release-year
  grouping, expandable watched runs, stable IDs and nullable metadata. The edit dialog updates
  name, description and order mode, then refreshes the header in place.
  Index expands item artwork inline. Reel shows a grid of lazy-loaded covers. The browser
  remembers the last view across lists and defaults to Index.
  `GET /watchlists/{id}/focus/{item_id}` updates the Reel dialog and the old/new
  selection buttons through HTMX, preserving the existing timeline rows.
- `POST /watchlists/{id}`: shared metadata update with v1's timestamp and empty-description
  semantics.
- `POST /rotations/move`: moves one lineup up or down against the current order inside
  an immediate transaction. Arrow controls send only `reference` and `direction`;
  `/rotations/reorder` retains complete-order requests for drag-and-drop and JSON callers.
- `/rotations/editor-watchlists` and `/search/watchlists`: filter destination choices
  without building lineups or loading cover and next-item metadata. The lineup editor
  and move picker read records and counts in one transaction; search needs records only.
- `/watchlists/{id}/reorder`: atomic custom-order moves from web drag or keyboard intents.
- `POST /watchlists/{id}/pause`, `/resume`, and `/skip`: pause stamps once, resume clears that stamp, and skip moves an unpaused list to the back of the rotation. HTMX refreshes Watch Now or the home grid. JSON callers receive the structured result.
- `GET /watchlists/{id}/delete` and `POST /watchlists/{id}/delete`: confirmation dialog and delete. A missing id is `404` with `Watchlist not found.` JSON callers receive `{ watchlistId, name }` from GET and `{ success, code, message, watchlistId }` from a successful POST. Non-HTMX HTML answers `303` to `/watchlists`. HTMX from the detail page answers `200` with `HX-Redirect: /watchlists`. HTMX from a home card answers `200` with `HX-Reswap: none`, swaps an OOB `Watchlist deleted` notification, closes the dialog via `dialog-close`, and refreshes the grid. Watch Now and a custom lineup detail refresh on `watchlist-deleted`.
- `POST /watchlists/{id}/rotate` and `/undo`: card watch or skip when the offered item is still next, plus undo of that receipt.
- `/search`: movie and television search through TMDB, game search through RAWG, book search through Google Books, comic search through ComicVine, plus custom-item creation. ComicVine volume additions expand into issues, and a single issue can be added by ID. Anime or manga shows the deprecation notice. Tabs, paged results, the custom-item dialog (`POST /search/custom`), and the
  detail sheet are HTMX fragments (`GET /search/watchlists` filters destination watchlists on the server). `POST /search/add` uses the shared provider and custom addition operations.
  HTMX success answers `200` with `HX-Reswap: none`, an OOB notification, `dialog-close`, and `search-added`; JSON callers receive the write result.
- `/watchlists/{id}/items/{item_id}/remove` and `/remove-parent`: content-negotiated confirmation dialogs and atomic single-item or parent-group removal.
- `/watchlists/{id}/items/{item_id}/move` and `/move-parent`: destination search and selection, beginning or end placement for custom order, and atomic movement shared with JSON and MCP callers.
- `/mcp`: `list_watchlists`, `search_watchlists`, `get_watchlist`, `find_watchlist_items`,
  `list_lineups`, `get_lineup`, `create_lineups`, `update_lineups`, `delete_lineups`,
  `set_lineup_watchlists`, `reorder_lineups`, `create_watchlists`, `update_watchlists`,
  `reorder_watchlist_items`, `edit_watchlist_items`, `set_watchlist_items_watched`,
  `remove_watchlist_items`, `remove_watchlist_parents`, `merge_watchlists`,
  `move_watchlist_items`, `move_watchlist_parents`,
  `search_media`, `skip_watchlists`, `delete_watchlists`, `add_media_to_watchlists`,
  `add_custom_items_to_watchlists`.
- `/health/live`: HTTP liveness.
- `/health/ready`: compatibility-validated application readiness.
- `/sync`: one Server-Sent Events stream of invalidation signals for the single v2 process. `event: invalidate` carries `{id, scopes}`. `event: refresh` carries `{"full":true}` when `Last-Event-ID` or `?last=` is older than the in-memory ring of 256 events, or newer than this process. The stream does not carry HTML. `static/live-sync.js` dispatches `live-invalidate` on `body`, and `#watchlist-refresh`, `#watch-now-refresh`, `#lineups-refresh`, and `#lineup-detail-refresh` re-GET their fragments. The same dispatch runs for a persisted `pageshow`, a visible `visibilitychange`, and the page lifecycle `resume` event. A fresh `EventSource` sends `?last=` because it cannot set `Last-Event-ID`; the header wins when the browser reconnects the same stream.

MCP uses the official rmcp SDK with JSON responses, legacy session headers and a fifteen-minute
idle timeout. The adapter preserves v1's session-not-found text and successful DELETE status.
Item cursors bind watchlist, page size, query and result view; summary cursors bind ordering
and normalized search. Result envelopes carry both text and structured content. Order tokens
use the same SHA-256 input as v1. MCP clients use `/mcp`.

`src/database/baseline.sql` is the initial schema applied by the first SeaORM migration
(existing databases that already have all four application tables are stamped without
re-running `CREATE` statements). Timestamps stay strings; JSON authors and
integer booleans preserve stored values. Name search uses NFC plus lowercase; detail text
search intentionally retains SQLite LIKE's ASCII case behavior and treats wildcard characters
literally.

Detail pages and reorder fragments share one feature-owned presentation module,
`src/features/watchlists/timeline.rs`. It turns a typed detail snapshot and filters into
the page or fragment with no Axum or database access, leaving HTTP extraction, content
negotiation, failures and response selection in the web adapter. Focused unit tests cover
title matching, release years and missing dates, poster resolution, custom/release ordering,
watched runs spanning years, empty results and unwatched-only filtering; HTTP regressions
remain covered by the fixture-backed `cargo test` suite, and `pnpm run test:v2:dom` covers the
HTMX and reorder DOM behavior.

Custom-order detail pages render their timeline as a Light DOM `<watchlist-reorder>` element.
HTMX owns row rendering and recovery responses; the element owns drag/keyboard interaction,
Sortable lifecycle and swap protection scoped to its subtree. Release-order pages use ordinary
timeline markup. Both orders initially render 25 visible items and keep watched groups together.
HTMX appends rows before the reader reaches the end. Search covers the full list, and
custom reorder uses the moved item and its neighbor, including rows appended during scrolling.

A watched toggle replaces the affected row or adjacent watched runs and updates progress,
queue focus and the up-next row out of band. An unchanged write can refresh the timeline
when the server cannot reconstruct the previous grouping.

Watchlist read state is split by responsibility. `item_order.rs` owns stored order-mode
decoding and the ordering SQL shared by reads and reorder; private `storage.rs` returns typed SeaORM entity models
and runs focused item queries; `summary.rs` owns progress, next-unwatched and cover
selection; `snapshot.rs` composes typed records, detail snapshots and summary reads and owns
their transactions. Summary reads use counts plus selected rows instead of loading every
item. The unfiltered Index uses full counts and reads enough ordered items for the first
rows and the next unwatched item. Order
tokens keep the v1 SHA-256 input. Unit tests cover progress, cover selection and stored
ordering; fixture-backed tests cover empty, partial and completed progress, nullable
metadata, order-token bytes, reorder semantics and reads after v1 writes.

Discovery is split the same way. `discovery/summary.rs` owns watchlist ordering, Unicode
name search and summary pages; `discovery/items/` owns item selectors, grouped titles and
item pages; private discovery code owns page windows, cursor binding and shared input
validation. Web and MCP build an operation-specific discovery request
(`SummaryDiscoveryRequest`, `GetDiscoveryRequest`, or `FindDiscoveryRequest`), call the
typed operation and project the typed `ItemPage` / `SummaryPage` result themselves. Legacy
MCP coercion, unknown-field filtering and JSON envelopes stay in `mcp.rs`.

The browse home is separate from MCP discovery. `browse/` turns one typed summary snapshot
into v1-style cards: stored recency ordering, NFC-plus-lowercase name matching, keyset
continuation cursors on `(last_watched_at, created_at, id)`, lifecycle sections, cover
selection, progress, next-item labels and paused dates. Search, lazy lifecycle disclosures,
and append-only infinite scroll (`#browse-more` with CSS lookahead and a clickable fallback
link) coordinate through HTMX on `#list-requests` (`hx-sync`), keeping `Completed`, `Empty`,
and `Paused` drawers above the active grid and preserving loaded cards and scroll depth across
Watch/Skip OOB swaps, SSE `live-invalidate` refreshes, and `bfcache` restores (`#browse-loaded`
watermark + `static/watchlist-browse-scroll.js`).
`snapshot.rs` reads the home summaries in one transaction with grouped counts
and mode-specific ranked selections instead of loading every item or issuing per-list
queries. `web/` chooses the full page, the grid fragment, or an append-only chunk;
HTMX search swaps `#watchlist-browse` and pushes the new URL while infinite scroll appends
chunks into `#watchlist-grid`. A
shared layout provides the v1 bottom navigation on the home and detail pages. Delete is
on the detail header menu and the shared card menu. Merge selection stays in `<watchlist-merge>` while
search swaps only the grid.

Reorder writes renumber the complete displayed sequence, keeping ranks contiguous even
when v1 deletions left gaps. Watchlist creation writes v1's pause and rotation defaults;
updates set `updated_at` explicitly because application-side timestamp hooks are expressed in
SQL rather than ActiveModel callbacks. Omitted creation fields keep stored defaults, and updates treat an empty description as
null. Modal dialogs open and close through native Invoker Commands (`commandfor` / `command`),
while `app.js` handles shared `dialog-close` / `dialog-open` triggers, pending-request cancel
guards, form resets on close, and popover menu trigger focus return. Web dialogs validate,
announce pending/failed requests, restore focus and refresh their list or detail surface
through HTMX.

V2 DOM regressions: `pnpm run test:v2:dom` runs the jsdom suites with Node's test runner.
The files are `tests/htmx-browser.cjs`, `tests/reorder-browser.cjs`,
`tests/item-edit-browser.cjs`, `tests/item-edit-concurrency-browser.cjs`,
`tests/item-remove-browser.cjs`, `tests/browse-browser.cjs`,
`tests/watchlist-form-browser.cjs`, `tests/watched-browser.cjs`,
`tests/custom-item-browser.cjs`, `tests/lineups-browser.cjs`, and
`tests/watchlist-merge-browser.cjs`. The suites exercise real HTMX requests and swaps, optimistic
keyboard reorder, drop anchors, blocked swaps during drags and saves, failed-save
reconciliation, filter/scroll/focus restoration, browse card sizing, watchlist-dialog open,
cancel, focus restoration, validation, and pending or error states, and watched-state clicks
that send an explicit flag, swap progress out of band, and preserve the previous state on failure. `tests/live-sync-browser.cjs` checks that an invalidate frame, a refresh frame, a persisted `pageshow`, a visible document, and a `resume` event each re-GET the refresh fragment, and that hiding the document or a non-persisted `pageshow` does not. They need the `.tool-versions` Node (`bash tools/pinned-node.sh pnpm run test:v2:dom`
on the host) and root `pnpm install --frozen-lockfile`, but no downloaded browser. Every pull
request runs the same command in the V2 DOM Tests job, so a failing DOM regression fails the
check.

V2 browser regressions: `pnpm run test:v2:browser` runs `tests/dialog-layout-browser.cjs`,
`tests/layout-shift-browser.cjs`, `tests/watchlists-home-browser.cjs`,
`tests/reorder-lifecycle-browser.cjs`, `tests/pwa-browser.cjs`,
`tests/focus-selection-browser.cjs`, and `tests/mobile-native-browser.cjs`. Each suite
reads `PLAYWRIGHT_BROWSERS` and defaults to `chromium`. Set `PLAYWRIGHT_BROWSERS=chromium,webkit` to also cover WebKit. When
`PLAYWRIGHT_CHROMIUM` is set, Chromium launches that executable. Otherwise Chromium launches
the executable pinned by the checked-in `playwright-core` version. WebKit and Firefox launch
with the playwright-core default executable. Install those browsers once with
`pnpm exec playwright-core install chromium webkit`. The Rust Tests job runs this script from
the repository root with `PLAYWRIGHT_BROWSERS=chromium,webkit`.

PWA install and update (`pwa-browser.cjs`) checks the manifest link and fields, the `/`
worker scope, content-addressed static precaching without page caching, an emulated waiting
update that shows the prompt and activates on `Update`, and prompt containment at `390x844`
and `1280x800`. It runs in a secure localhost context and does not claim physical-device or
deployed install evidence.

Dialog viewport layout (`dialog-layout-browser.cjs`) checks that the dialog stays inside the
viewport at `1280x900` and `390x844` after the page scrolls.

Reorder custom-element lifecycle (`reorder-lifecycle-browser.cjs`) checks that
`<watchlist-reorder>` upgrades, rebinds after an inner fragment swap, and releases listeners
after the element is removed.

Watchlists home layout (`watchlists-home-browser.cjs`, also `pnpm run test:v2:home`) boots a
disposable fixture database and v2 process, then renders `/watchlists` at `320x568`,
`390x844`, `768x1024`, and `1280x800`. It fails with measured and expected values when the grid
density per width (two phone columns and four tablet/desktop columns, with the expected rows),
horizontal overflow, a sort control, the hidden empty-search clear control, or the populated
clear control's placement inside the search field regresses. Failed viewports write full-page
screenshots to `tests/artifacts/watchlists-home` (override the directory with
`JANUS_VISUAL_ARTIFACTS`), and CI uploads them as artifacts.

For isolated end-to-end verification of Janus against a disposable SQLite database
with saved transcripts, ARIA snapshots, and screenshots, use the `verify` skill
(`.agents/skills/verify/SKILL.md`). Coding standards live in
[`CONTRIBUTING.md`](../CONTRIBUTING.md).
