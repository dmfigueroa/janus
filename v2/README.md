# Janus v2

One Rust crate serves HTML, local assets and MCP. Dialog and layout values use
[browser-ready Open Props tokens](https://open-props.style/) served from `static/vendor`. V2 owns watchlist reads, create/edit,
reordering, TMDB movie and television search and additions, RAWG game search and additions, Google Books search and additions, and their MCP tools; v1 remains the application for the remaining writes.
Requires Rust 1.94.0 and a native C compiler.
Production needs no Node runtime or frontend build.

```sh
cd v2
DATABASE_URL=/absolute/path/to/existing/sqlite.db cargo run --locked
cargo check --locked
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release
```

For visual work, start from [V1-UI-MAP.md](V1-UI-MAP.md) to find the v1 reference component
and v2 template/styles for a UI area, then record evidence in [PARITY.md](PARITY.md).
`pnpm run preview:local` seeds a disposable database, builds and starts
the v2 process, and starts the v1 dev server. It prints both local URLs. During `pnpm run dev`
from the repository root, Nitro proxies `/v2` and `/v2/**` to `127.0.0.1:3001`, so the v1 dev
server can preview the separate v2 process at `http://localhost:3000/v2`. This development
proxy is not part of the production v1 bundle; deployment routing is handled by the reverse proxy
in front of the separate v2 service.

Compare the two UIs with Playwright screenshots after `preview:local`:

```sh
pnpm run visual:compare -- --route /watchlists
pnpm run visual:compare -- --route /watchlists --click "Create New List"
pnpm run visual:compare -- --route /watchlists/1 \
  --scroll 600 \
  --click-v1 "button=Watchlist actions" \
  --click-v1 "menuitem=Edit watchlist" \
  --click-v2 "button=Watchlist actions" \
  --click-v2 "button=Edit watchlist" \
  --wait "#watchlist-dialog" \
  --assert-in-viewport "#watchlist-dialog"
```

The second command opens the dialog in both versions and writes `-v1.png` and `-v2.png`
under the system temporary directory. Repeat `--click` to run a click sequence in both
versions, or use `--click-v1` and `--click-v2` for version-specific controls. A
`role=accessible name` prefix targets a role instead of page text. `--scroll` positions the
page before clicking, `--wait` holds until a selector is visible, and `--assert-in-viewport`
fails when the selector leaves the viewport. Inspect both images rather than relying on
measured values alone. If no Chromium build is available, run
`pnpm exec playwright-core install chromium` once (or set `PLAYWRIGHT_CHROMIUM` to an existing
executable).

### Parity layout rule

Render both v1 and v2 in a browser at `390x844` and `1280x800` before proposing a layout
option or claiming parity. The supporting evidence is measured geometry or screenshots from
both rendered pages at both viewports: element boxes, gaps, alignment, distribution and
scroll behavior, captured before the change is described. Framework props, component source
and earlier reasoning are not parity evidence; they can describe a rule while missing what
the page actually renders. No layout option is offered and no parity claim is made until
both versions have been measured, and when rendered geometry disagrees with source, the
geometry wins. Record the route, viewports and measurement or screenshot paths in
[PARITY.md](PARITY.md) as the evidence for the claim.

Tests require root `pnpm install --frozen-lockfile` under a supported Node version because their disposable SQLite
files are created by the actual v1 Drizzle migrator. From the repository root, `pnpm run test:v2`
runs `cargo test --locked` under the `.tool-versions` Node (through `tools/pinned-node.sh`), so
the fixture tests find that Node on `PATH` and need no manual `JANUS_TEST_NODE`; extra arguments
are appended to the cargo command. Set `JANUS_TEST_NODE` yourself to override that choice, and
point it at the same Node (`bash tools/pinned-node.sh node -p process.execPath`). Node is a test
fixture dependency only.

`JANUS_V2_BIND` defaults to `127.0.0.1:3001`. `DATABASE_URL` is a required filesystem path,
as in v1. Missing files, incompatible schema and unsupported stored values fail startup.
The connection supports create, update and reorder writes, never creates a file, enforces
`foreign_keys = ON` and `PRAGMA foreign_key_check` at startup, and leaves journal mode unchanged.
The pool has at most two connections, a five-second connect/acquire timeout and five-second
SQLite busy timeout. V1 alone owns migrations. No schema-sync/migration features are enabled.
The existing directory must be mounted, including WAL/SHM sidecars.

- `/v2`: Watch Now when the database is ready, rendering enabled automatic and custom lineups in configured `rank` order with global recency cards (up to three featured cards, upcoming chips for positions 4–6, custom heading links, `View all` when a custom lineup has more than six eligible lists), a `Customize` link to `/v2/rotations`, card watch or skip, and pause, resume, or skip. The smoke page remains only when no database is configured.
- `/v2/rotations`: Manage Lineups page for creating, editing, enabling/disabling, deleting, and reordering automatic and custom lineups (`GET/POST /v2/rotations`, `GET /v2/rotations/new`, `POST /v2/rotations/enable`, `POST /v2/rotations/reorder`, `GET/POST /v2/rotations/custom/{id}/edit`, `GET/POST /v2/rotations/custom/{id}/delete`) with pointer, keyboard, and arrow controls, live status announcements, and failed-save reconciliation.
- `/v2/rotations/custom/{id}`: custom lineup detail showing all eligible members in global recency order with `Edit lineup` dialog and HTMX card rotation, pause, skip, and undo (`404` for system, non-positive, or missing IDs).
- `/v2/static/*`: every embedded static file is hashed with SHA-256 at build time and
  exposes a generated `*_URL` constant (`APP_CSS_URL`, `APP_JS_URL`, `BROWSE_JS_URL`, ...).
  Templates reference those constants, so a URL changes exactly when its bytes do. The
  current version is served as immutable; any other version revalidates against its ETag, so
  an old cached copy cannot pair with new markup. Files without a browser content type are
  left out of the binary and are not served. HTML responses are the deploy's unversioned
  entry point, so every GET page and fragment is served `Cache-Control: no-cache` with a
  content ETag and answers a matching `If-None-Match` with `304`.
- `/v2/manifest.webmanifest` and `/v2/sw.js`: build-derived PWA install and update assets.
  The manifest keeps v1's name, standalone display, `lang`, pink theme, dark background and
  icons while moving `start_url` and `scope` to `/v2/`. The worker precaches only this
  build's content-addressed `/v2/static/*` URLs under a `janus-v2-*` cache, leaves pages and
  fragments network-only, and never introduces offline writes. `v2/static/pwa.js` registers
  it under the `/v2/` scope, shows a persistent `Update available` status for a waiting
  worker, and reloads after `SKIP_WAITING`. V1 keeps `/` and its own Workbox caches.
- `/v2/watchlists`: v1-style home grid with covers, progress, next item, paused dates,
  lifecycle sections, Unicode name search and continuation pages. Search swaps only the grid
  through HTMX and keeps the URL in sync. Create tile and mobile button open the native dialog.
  `POST /v2/watchlists` creates through the shared operation; HTMX swaps the refreshed grid,
  while JSON callers receive the structured result. `Merge lists` selects cards without
  leaving the grid. `GET /v2/watchlists/merge` loads the confirmation dialog and
  `POST /v2/watchlists/merge` runs the shared merge; HTML success exits selection and
  refreshes the grid, while JSON callers receive the structured result.
- `/v2/watchlists/{id}`: existing items in release/custom order, text filtering, release-year
  grouping, expandable watched runs, stable IDs and nullable metadata. The edit dialog updates
  name, description and order mode, then refreshes the header in place.
- `POST /v2/watchlists/{id}`: shared metadata update with v1's timestamp and empty-description
  semantics.
- `/v2/watchlists/{id}/reorder`: atomic custom-order moves from web drag or keyboard intents.
- `POST /v2/watchlists/{id}/pause`, `/resume`, and `/skip`: pause stamps once, resume clears that stamp, and skip moves an unpaused list to the back of the rotation. HTMX refreshes Watch Now or the home grid. JSON callers receive the structured result.
- `GET /v2/watchlists/{id}/delete` and `POST /v2/watchlists/{id}/delete`: confirmation dialog and delete. A missing id is `404` with `Watchlist not found.` JSON callers receive `{ watchlistId, name }` from GET and `{ success, code, message, watchlistId }` from a successful POST. Non-HTMX HTML answers `303` to `/v2/watchlists`. HTMX from the detail page answers `200` with `HX-Redirect: /v2/watchlists`. HTMX from a home card answers `204`, announces `Watchlist deleted`, and refreshes the grid. Watch Now and a custom lineup detail refresh on `watchlist-deleted`.
- `POST /v2/watchlists/{id}/rotate` and `/undo`: card watch or skip when the offered item is still next, plus undo of that receipt.
- `/v2/search`: movie and television search through TMDB, game search through RAWG, book search through Google Books, comic search through ComicVine, plus custom-item creation. ComicVine volume additions expand into issues, and a single issue can be added by ID. Anime or manga shows the deprecation notice. Tabs, paged results, the custom-item dialog (`POST /v2/search/custom`), and the
  detail sheet are HTMX fragments. `POST /v2/search/add` uses the shared provider and custom addition operations.
  HTMX success is `204` with `search-added`; JSON callers receive the write result.
- `/v2/watchlists/{id}/items/{item_id}/remove` and `/remove-parent`: content-negotiated confirmation dialogs and atomic single-item or parent-group removal.
- `/v2/watchlists/{id}/items/{item_id}/move` and `/move-parent`: destination search and selection, beginning or end placement for custom order, and atomic movement shared with JSON and MCP callers.
- `/v2/mcp`: `list_watchlists`, `search_watchlists`, `get_watchlist`, `find_watchlist_items`,
  `list_lineups`, `get_lineup`, `create_lineups`, `update_lineups`, `delete_lineups`,
  `set_lineup_watchlists`, `reorder_lineups`, `create_watchlists`, `update_watchlists`,
  `reorder_watchlist_items`, `edit_watchlist_items`, `set_watchlist_items_watched`,
  `remove_watchlist_items`, `remove_watchlist_parents`, `merge_watchlists`,
  `move_watchlist_items`, `move_watchlist_parents`,
  `search_media`, `skip_watchlists`, `delete_watchlists`, `add_media_to_watchlists`,
  `add_custom_items_to_watchlists`.
- `/v2/health/live`: HTTP liveness.
- `/v2/health/ready`: compatibility-validated application readiness.

MCP uses the official rmcp SDK with JSON responses, legacy session headers and a fifteen-minute
idle timeout. The adapter preserves v1's session-not-found text and successful DELETE status.
Item cursors bind watchlist, page size, query and result view; summary cursors bind ordering
and normalized search. Result envelopes carry both text and structured content. Order tokens
use the same SHA-256 input as v1. Existing MCP clients remain on v1.

`src/database/v1-schema.json` is generated through v1 migrations by
`node v2/tools/capture-v1-schema.cjs`. It captures column types, defaults, nullability, primary
keys, foreign keys and indexes. Reconcile v1 changes before regenerating it. Lint runs
`pnpm run check:v1-schema` and fails when this file differs from a fresh capture. V2 only reads
this contract. Timestamps stay strings; JSON authors and integer booleans preserve
v1 values. Name search uses NFC plus lowercase; detail text search intentionally retains
SQLite LIKE's ASCII case behavior and treats wildcard characters literally.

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
timeline markup and do not register reorder behavior.

Watchlist read state is split by responsibility. `item_order.rs` owns stored order-mode
decoding and the ordering SQL shared by reads and reorder; private `storage.rs` decodes rows
and runs focused item queries; `summary.rs` owns progress, next-unwatched and cover
selection; `snapshot.rs` composes typed records, detail snapshots and summary reads and owns
their transactions. Summary reads use counts plus selected rows instead of loading every
item, while detail derives the same summary rules from its already loaded snapshot. Order
tokens keep the v1 SHA-256 input. Unit tests cover progress, cover selection and stored
ordering; fixture-backed tests cover empty, partial and completed progress, nullable
metadata, order-token bytes, reorder semantics and reads after v1 writes.

Discovery is split the same way. `discovery/summary.rs` owns watchlist ordering, Unicode
name search and summary pages; `discovery/items.rs` owns item selectors, grouped titles and
item pages; private discovery code owns page windows, cursor binding and shared input
validation. Web and MCP build an operation-specific discovery request
(`SummaryDiscoveryRequest`, `GetDiscoveryRequest`, or `FindDiscoveryRequest`), call the
typed operation and project the typed `ItemPage` / `SummaryPage` result themselves. Legacy
MCP coercion, unknown-field filtering and JSON envelopes stay in `mcp.rs`.

The browse home is separate from MCP discovery. `browse.rs` turns one typed summary snapshot
into v1-style cards: stored recency ordering, NFC-plus-lowercase name matching, bound
continuation cursors, lifecycle sections, cover selection, progress, next-item labels and
paused dates. A Light DOM `<watchlist-browser>` owns search, continuation, busy state, status
announcements and request coordination; its HTMX listeners only handle requests initiated
inside that element. Search and continuation share a replace policy, so a newer query cancels
an older page request instead of allowing stale results to win. The server-rendered cursor
still replaces the current result page and remains bound to the normalized query.
`snapshot.rs` reads the home summaries in one transaction with grouped counts
and mode-specific ranked selections instead of loading every item or issuing per-list
queries. `web.rs` chooses the full page or the grid fragment;
HTMX search and pagination swap only `#watchlist-browse` and push the new URL. A
shared layout provides the v1 bottom navigation on the home and detail pages. Delete is
on the detail header menu and the shared card menu. Merge selection stays in `<watchlist-merge>` while
search swaps only the grid.

Reorder writes renumber the complete displayed sequence, keeping ranks contiguous even
when v1 deletions left gaps. Watchlist creation writes v1's pause and rotation defaults;
updates set `updated_at` explicitly because SeaORM does not supply Drizzle's application-side
hook. Omitted creation fields keep stored defaults, and updates treat an empty description as
null. `watchlist-dialog.js` keeps dialog state and lifecycle handlers in a single controller;
dialog and form styles are scoped to the native dialog. Web dialogs validate, announce
pending/failed requests, restore focus and refresh their list or detail surface through HTMX.
See [PARITY.md](PARITY.md) for evidence and outstanding acceptance.

V2 DOM regressions: `pnpm run test:v2:dom` runs the jsdom suites with Node's test runner.
The files are `v2/tests/htmx-browser.cjs`, `v2/tests/reorder-browser.cjs`,
`v2/tests/item-edit-browser.cjs`, `v2/tests/item-edit-concurrency-browser.cjs`,
`v2/tests/item-remove-browser.cjs`, `v2/tests/browse-browser.cjs`,
`v2/tests/watchlist-form-browser.cjs`, `v2/tests/watched-browser.cjs`,
`v2/tests/custom-item-browser.cjs`, `v2/tests/lineups-browser.cjs`, and
`v2/tests/watchlist-merge-browser.cjs`. The suites exercise real HTMX requests and swaps, optimistic
keyboard reorder, drop anchors, blocked swaps during drags and saves, failed-save
reconciliation, filter/scroll/focus restoration, browse card sizing, watchlist-dialog open,
cancel, focus restoration, validation, and pending or error states, and watched-state clicks
that send an explicit flag, swap progress out of band, and reload the timeline after a failure. They need the `.tool-versions` Node (`bash tools/pinned-node.sh pnpm run test:v2:dom`
on the host) and root `pnpm install --frozen-lockfile`, but no downloaded browser. Every pull
request runs the same command in the V2 DOM Tests job, so a failing DOM regression fails the
check.

V2 browser regressions: `pnpm run test:v2:browser` runs `v2/tests/dialog-layout-browser.cjs`,
`v2/tests/layout-browser.cjs`, `v2/tests/watchlists-home-browser.cjs`,
`v2/tests/reorder-lifecycle-browser.cjs`, `v2/tests/search-layout-browser.cjs`, and
`v2/tests/pwa-browser.cjs`. Each suite reads `PLAYWRIGHT_BROWSERS` and defaults
to `chromium`. Set `PLAYWRIGHT_BROWSERS=chromium,webkit` to also cover WebKit. When
`PLAYWRIGHT_CHROMIUM` is set, Chromium launches that executable. Otherwise Chromium launches
the executable pinned by the checked-in `playwright-core` version. WebKit and Firefox launch
with the playwright-core default executable. Install those browsers once with
`pnpm exec playwright-core install chromium webkit`. The Rust Tests job runs this script from
the repository root with `PLAYWRIGHT_BROWSERS=chromium,webkit`.

PWA install and update (`pwa-browser.cjs`) checks the manifest link and fields, the `/v2/`
worker scope, content-addressed static precaching without page caching, an emulated waiting
update that shows the prompt and activates on `Update`, and prompt containment at `390x844`
and `1280x800`. It runs in a secure localhost context and does not claim physical-device or
deployed install evidence.

Dialog viewport layout (`dialog-layout-browser.cjs`) checks that the dialog stays inside the
viewport at `1280x900` and `390x844` after the page scrolls.

Reorder custom-element lifecycle (`reorder-lifecycle-browser.cjs`) checks that
`<watchlist-reorder>` upgrades, rebinds after an inner fragment swap, and releases listeners
after the element is removed.

Full-page layout regression (`layout-browser.cjs`) builds the v2 debug binary, creates a
disposable v1-migrated fixture database, starts its own v2 process on a free port, and stops
it afterwards. It renders `/v2/watchlists` at `390x844` and `1280x800` and fails with measured
and expected values when footer items leave one row or drift horizontally, the grid loses its
two mobile or four desktop columns, a card exceeds the 220px cap, or the visible `Watchlists`
section `<h2>` (under `<h1>My Lists</h1>`) regresses. Expected values come from
`v2/tests/v1-layout-baseline.json`, recorded from the v1 home. To refresh that baseline, start
`pnpm run preview:local` in another terminal and run
`JANUS_LAYOUT_RECORD=1 node --test v2/tests/layout-browser.cjs` (set `JANUS_V1_BASE_URL` for a
different v1 address). That record path launches Chromium only.

Watchlists home layout (`watchlists-home-browser.cjs`, also `pnpm run test:v2:home`) boots the
same disposable fixture database and v2 process, then renders `/v2/watchlists` at `320x568`,
`390x844`, `768x1024`, and `1280x800`. It fails with measured and expected values when the grid
density per width (two phone columns and four tablet/desktop columns, with the expected rows),
horizontal overflow, a sort control, the hidden empty-search clear control, or the populated
clear control's placement inside the search field regresses. Failed viewports write full-page
screenshots to `v2/tests/artifacts/watchlists-home` (override the directory with
`JANUS_VISUAL_ARTIFACTS`), and CI uploads them as artifacts.

For isolated end-to-end verification across both v1 and v2 against a disposable SQLite database
with saved transcripts, ARIA snapshots, and screenshots, use the `verify` skill
(`.agents/skills/verify/SKILL.md`). Coding standards for both v1 and v2 live in
[`CONTRIBUTING.md`](../CONTRIBUTING.md).
