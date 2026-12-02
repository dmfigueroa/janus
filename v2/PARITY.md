# V2 parity baseline

For visual work, [V1-UI-MAP.md](V1-UI-MAP.md) maps each parity-relevant v1 UI area to its v2 template and stylesheet counterpart. Use [README.md](README.md) for commands and test suites, [`../deploy/README.md`](../deploy/README.md) for container coexistence and routing, and this ledger for baseline revision, parity checklists, and outstanding acceptance.

## V1 parity baseline

- **Source baseline:** `456a15aa6c6c90b970d16e1661d027ee20986238` (2026-11-16, latest commit touching `src/`, `public/`, or `drizzle/`).
- **Previous baseline:** `669a385b8efa855adfad93f73b734cc5c9a4e709` (2026-11-11).
- **Schema contract:** zero changes to `drizzle/` or `public/` between `669a385` and `456a15a`. V2 validates existing databases against `v2/src/database/v1-schema.json`.

### Reconciled v1 deltas (`669a385` → `456a15a`)

- `#286` (`69262d3`), `#288` (`74ae825`), `#290` (`5d4b244`), `#291` (`4195573`), `#300` (`ac193d3`), `#302` (`867e18d`), `#310` (`2c51ba9`): internal v1 refactors (lifecycle/cache sharing, lineup configuration transactions, optimistic detail cache, item/title discovery modules, Ky provider client, date-fns release-date parsing, reorder hook consolidation). No schema or external contract change.
- `#287` (`161dcac`): discriminated `MediaSearch` outcomes shared across search route and MCP `search_media`; preserve when porting provider search.
- `#289` (`8008b5a`): custom additions now reject anchored insertion on release-ordered watchlists (matching provider additions); preserve when porting custom additions.
- `#304` (`7908ca2`): v1 timeline virtualization (no v2 impact) plus custom reorder ordering against displayed order and full list renumbering (already matched by v2 `#254`).
- `#309` (`44db26d`): structured provider and MCP observability logging in v1.
- `#311` (`456a15a`): opt-in `SEED_ON_STARTUP=true` preview seeding (`src/db/Seed.ts`); v2 compatibility unaffected.
- `#383`: v1 mixed-batch MCP entry constraint and refinement failures that previously returned whole-call `-32602` now return per-entry `validation_error`. Empty batches and malformed containers still abort the call. `test/integrations/McpBatchIsolation.test.ts` pins the v1 per-entry results. `contracts/mcp-watchlists.json` case `batch-malformed-params-characterization` records only the empty-batch abort. v2 still rejects an invalid `itemOrderMode` or reorder `position` for the whole call.

For each later v1 commit, inspect `git diff <baseline>..<new revision> -- src public drizzle`, append the revision and behavioral delta here, update affected checklist rows, and re-verify before advancing the baseline. Schema deltas require compatibility reconciliation and regeneration of `v2/src/database/v1-schema.json`.

## Setup evidence

- [x] Independent Rust crate, rendered smoke page, local assets, and mounted MCP.
- [x] Local fail-closed database compatibility and readiness.
- [x] Deployed v1/v2 revision reconciliation and shared-volume inspection (`#253`, 2026-11-11).
- [ ] Complete Cloudflare Access-authenticated routing/client verification.

## Workflow checklist

- [x] Watchlist listing and name search through web/MCP reads (`#253`, `#256`, `#307`).
- [x] Watchlist create and edit (`#257`, `#318`); delete and merge remain outstanding.
- [x] Existing detail reads, text filters, stored release/custom order, and release-year/watched grouping (`#253`; detail layout parity verified against live v1 on `/watchlists/1` and `/watchlists/4` at `390x844` and `1280x800` covering header actions popover, search icon spacing, right-aligned `All`/`Unwatched` segmented filter, release vertical timeline spine, poster frame sizing/type markers, runtime metadata, circular watched status indicator, borderless custom drag handles, and endcap pill; measurements and screenshots in `/tmp/janus-detail-parity-final/`).
- [x] Hidden-item-safe custom reorder with contiguous full renumbering (`#254`, `#364`).
- [x] Order-mode changes (`#365`, `#369`, `#375`): switching `release` → `custom` initializes contiguous custom ranks in v1 release order (`release_date` empty/null last, `release_date ASC`, `id ASC`) atomically in both v1 and v2 when no saved ranks exist (and opportunistically repairs legacy all-NULL custom watchlists when saved in `custom` mode); switching back preserves ranks while release ordering resumes; detail `#watchlist-refresh` reconciles `#watchlist-form` out-of-band (`hx-select-oob="#watchlist-form"`).
- [ ] Provider search/details/pagination and additions; TV/comic expansions.
  - [x] TMDB movie and TV search, detail, pagination, and episode expansion (`#269`). ComicVine expansion remains outstanding.
- [x] Custom additions, anchored insertion, duplicates, and partial outcomes (including `#289` release-mode anchor rejection).
  - [x] TMDB additions cover duplicates, `no_new_items`, destination failures, and a failed season that does not insert (`#269`).
  - [x] Custom-item creation (`#259`): shared `addition/custom.rs` (`CustomItemAddition`, `CustomItemKind`, `add_custom_item`, `custom_parent_id`) serving both web (`Create Custom Item` triggers on `/v2/search` empty and end-of-results `#search-end`, native modal `<dialog id="custom-item-dialog">` -> `POST /v2/search/custom` -> `#search-dialog` handoff -> `POST /v2/search/add` with stable `custom-<uuid>` duplicate detection) and MCP `add_custom_items_to_watchlists` (independent ordered batch outcomes, custom episode Unicode `parentId`, `beginning`/`end`/`before`/`after` anchored insertion with contiguous rank renumbering, release-mode anchor `not_custom_mode` rejection, and `tv` `unsupported` rejection after destination checks). Measured against live v1 and v2 on `/search?query=&type=movie` (`/v2/search?query=&type=movie`) at `390x844` (button v1 `203x40` vs v2 `207x44`, dialog v1 `358x598` vs v2 `356x542`, both in viewport) and `1280x800` (button v1 `203x40` vs v2 `207x44`, dialog v1 `448x440` vs v2 `384x460`, both in viewport); live E2E added `Local Festival Short` (book, `2026-05-14`) at `Beginning` of custom-ordered `Reading List`, verified position 1 on both `/v2/watchlists/4` and `/watchlists/4` with contiguous ranks `1..5` and zero FK violations, and verified custom TV rejection in `#search-add-alert`. Screenshots and `measurements.json`: `/tmp/janus-issue259-evidence/`.
- [ ] Edited metadata, item/parent removal, and movement.
  - [x] Watchlist item metadata editing (`#260`): shared domain primitives (`ItemTitle`, `ReleaseDate`, `PosterPath`, `FieldPatch`, `WatchlistItemChanges`) and atomic `UPDATE watchlist_items ... WHERE id = ? AND watchlist_id = ? RETURNING id` write serving both content-negotiated web endpoints (`GET /v2/watchlists/{id}/items/{item_id}/edit`, `POST /v2/watchlists/{id}/items/{item_id}`) and MCP `edit_watchlist_items`; v1-matching row action trigger (`More actions for <title>` → `Edit`, `44x44` on both v1 and v2), native modal `<dialog id="item-edit-dialog">` with live `no-referrer` poster preview, `YYYY`/`YYYY-MM-DD` date entry and clear, `aria-busy` locking, draft retention on failure, detail reconciliation via `HX-Trigger`, and focus restoration (with `#query` fallback when filtered out). Measured against live v1 and v2 on `/watchlists/1` (`/v2/watchlists/1`) at `390x844` (v1 dialog `358x498`, v2 dialog `356x442`) and `1280x800` (v1 dialog `512x422`, v2 dialog `384x442`), screenshots in `/tmp/janus-issue260-evidence/`. Item/parent removal (`#265`) and movement (`#266`) remain outstanding.
- [x] Watch, quiet watch, unwatch, idempotence, and rotation recency (`#261`). `POST /v2/watchlists/{id}/items/{item_id}/watched` and MCP `set_watchlist_items_watched` take an explicit `isWatched` flag. Recency advances only on a rising edge when `updateWatchlistRecency` is true. A repeated target returns `watched_updated` and does not write. On an isolated Reading List, a status click moved progress from `1/4 Watched` to `2/4 Watched` / `50% Complete` and `last_watched_at` from `2026-12-01 00:21:33.032` to `2026-12-01 00:23:13.376`. Unwatch at `390x844` restored `1/4 Watched` / `25% Complete` and left that timestamp. Quiet watch of The Way of Kings returned `2/4 Watched` / `50% Complete` with `is_watched` 1 and the same timestamp. Transcripts and rows: `/tmp/janus-verify-evidence/watched-261/watchlist-timeline-and-progress/`. At `390x844` and `1280x800` on `/watchlists/4` and `/v2/watchlists/4`, the v1 status button measures 44×44 and the v2 `.item-status` button measures 24×24 with padding 0 and a 1px border, the box already set by `.item-status`. The quiet label `Mark watched without updating list` stays inside both viewports (v1 about 298×36, v2 267×40). Screenshots and `measurements.json`: `/opt/cursor/artifacts/issue-261-layout/`. The v2 detail menu still has Edit only beside quiet watch.
- [x] Watch Now, skip, pause, derived completion, and empty watchlists (`#262`). Eligible watchlists render at `/v2` in global recency order with the next unwatched item. Pause, resume, and skip are on the card menu. Watch and skip on the card require the offered item to still be next, and undo restores that receipt while keeping the active browse query and cursor. Paused, completed, and empty lists stay off Watch Now. Completion stays derived. MCP `skip_watchlists` is the only new tool. Lineup grouping is `#263` and lineup editing is `#264`. Delete is not on the card menu. On a seeded stack, marking Black Panther watched moved Marvel to the back and offered Undo. Undo restored the item and the original position. Pausing Star Wars removed it from Watch Now. Resuming it from My Lists cleared the pause. A menu skip and a card skip moved Star Wars and Reading List to the back and left The Clone Wars and The Name of the Wind unwatched. Pausing the remaining lists showed "No eligible watchlists". Search for "star" stayed filtered across pause and resume. Evidence: `/tmp/janus-verify-evidence/watch-now-262/watch-now/` at `1280x800` and `390x844`.
- [x] Automatic/custom lineups, membership, enablement, and ordering (`#263`, `#264`).
  - [x] Automatic and existing custom lineup viewing (`#263`): `/v2` Watch Now renders enabled lineups in configured `rank` order with up to three featured cards, `"Coming up after these"` chips for eligible watchlists 4–6, custom heading links to `/v2/rotations/custom/{id}`, and `View all` when a custom lineup has more than six eligible watchlists. `/v2/rotations/custom/{id}` shows all eligible members in global recency order with HTMX card rotation, pause, skip, and undo, returning `404` for system, non-positive, or missing IDs. Paused, completed, and empty watchlists remain configured in custom lineups and stay excluded from eligible display. First-use reads idempotently seed the five automatic lineups (`Movies`, `TV`, `Games`, `Books`, `Comics`) and startup validation rejects invalid stored `lineups` rows. MCP `list_lineups` and `get_lineup` match v1 schemas and responses. Measured against live v1 and v2 on `/` (`/v2`) and `/rotations/custom/6` (`/v2/rotations/custom/6`) at `1280x800` (cards `240px` wide with `16px` gap on both, custom heading link `44px` tall on both, upcoming chip `183x35` on both, `0` horizontal overflow) and `390x844` (two `171px` columns at `x=16, 203` on both, upcoming chip `183x35` on both, `0` horizontal overflow), plus live Watch Now -> custom detail -> Skip -> Undo and `/v2/mcp` checks; screenshots and `measurements.json` in `/tmp/janus-verify-evidence/lineups-263/`.
  - [x] Lineup creation, configuration, enablement, deletion, and reordering (`#264`): shared `v2/src/features/lineups/write.rs` (`create_custom_lineup`, `save_custom_lineup`, `update_lineup`, `set_lineup_watchlists`, `delete_lineup`, `reorder_lineups`) running inside `IMMEDIATE` transactions with single-transaction automatic-lineup seeding, NFC+lowercase uniqueness and reserved system-name validation, configured-but-ineligible membership preservation, cascade-only custom deletion without renumbering ranks, and complete-order 0-indexed rank renumbering. Web UI adds Watch Now `Customize` -> `/v2/rotations` (`Manage Lineups`), custom detail `Edit lineup`, native `<dialog closedby="any">` create/edit and delete confirmation dialogs (`Cancel` autofocused on delete), client watchlist search/`Show selected only`/`Clear filters`, pointer SortableJS + keyboard (`Alt+Arrow` and Space/Enter grab-drop-Escape) + Up/Down arrow reorder controls with polite live announcements and failed-save reconciliation, and inline row rollback for enable toggle failures. MCP ports `create_lineups`, `update_lineups`, `delete_lineups`, `set_lineup_watchlists`, and `reorder_lineups` with full `v1 ↔ v2` differential and shared-DB parity (`pnpm run test:parity`). Measured against live v1 and v2 on `/` (`/v2`) and `/rotations` (`/v2/rotations`) at `1280x800` (Watch Now `Customize` button v1 `136x44` vs v2 `140x44` on same row as heading, Create Lineup dialog v1 `512x668` at `x=384` vs v2 `512x674` at `x=384`, Manage Lineups drag handle and arrow controls `44x44` on both, `0` horizontal overflow) and `390x844` (Watch Now `Customize` v1 `136x44` vs v2 `140x44` on same row, Create Lineup dialog v1 `366x688` vs v2 `356x694`, all controls `44x44`, `0` horizontal overflow), plus live E2E create/reorder/reload/disable/Watch Now/custom-detail rename/v1 cross-read/delete with `0` FK violations; screenshots and `measurements.json` in `/tmp/janus-verify-evidence/lineups-264/`.

  Watch Now Skip toast on `/` and `/v2`: compared the light and dark desktop screenshots at `1280x800` and the light mobile screenshots at `390x844`. Both place the toast 16 px above the viewport bottom and render a 63 × 32 px Undo button. V2 keyboard activation of Undo restores the card action, and both the Undo offer and the confirmation expire. Screenshots and geometry are in `/tmp/janus-verify-evidence/toast-probe/` (v1) and `/tmp/janus-verify-evidence/toast-final/` (v2).

- [ ] Navigation, theme, dialogs, notifications, and confirmations.
- [ ] Focus/scroll/filter preservation; keyboard, touch, and failed-save recovery.
- [ ] Clipboard, installation, service-worker updates, and caching.
- [ ] Provider mappings/configuration errors/unavailable categories, deterministic fixtures.
- [ ] Shared v1-created SQLite round trips, schema preservation, locks, and rollback.
- [ ] MCP schemas/envelopes/defaults/annotations/pagination/batch isolation.
- [ ] MCP initialization, sessions, termination, and expiry.
- [ ] Local browser checks, deployed Access checks, real-client, and real-device acceptance.
- [ ] Resource measurements and owner acceptance before v1 retirement.

## MCP source inventory

20 of 27 tools are implemented in v2 (`v2/src/features/watchlists/mcp/`); the remaining 7 are unported and tracked in the machine-enforced manifest [`contracts/mcp-watchlists.json`](../contracts/mcp-watchlists.json) (gated by `test/integrations/McpCompliance.test.ts`, `v2/tests/mcp_compliance.rs`, and `pnpm run test:parity`). Reference contracts live in `src/app/mcp/`.

- [x] `add_custom_items_to_watchlists` (`#259`): independent ordered batch outcomes (including malformed/wrong-type entry isolation), custom episode `parentId` URI-encoding, `beginning`/`end`/`before`/`after` anchored insertion, release-mode anchor `not_custom_mode`, custom `tv` `unsupported`, and `v1 ↔ v2` differential and shared-DB parity.
- [x] `add_media_to_watchlists`
- [x] `create_lineups` (`#264`): ordered independent batch creation of custom lineups with trimmed names, NFC+lowercase duplicate/reserved rejection, and per-entry malformed-input isolation.
- [x] `create_watchlists`
- [x] `delete_lineups` (`#264`): ordered independent batch deletion of custom lineups cascading memberships without deleting watchlists; rejects automatic lineups as `forbidden`.
- [ ] `delete_watchlists`
- [x] `edit_watchlist_items`
- [x] `find_watchlist_items`
- [x] `get_lineup` (`#263`): reads automatic or custom lineup by explicit `reference`, preserving configured vs eligible watchlists, returning `not_found` for missing or mismatched kinds, and rejecting malformed references as tool errors.
- [x] `get_watchlist`
- [x] `list_lineups` (`#263`): idempotently seeds the five automatic lineups when missing and lists all lineups in configured `rank` order with global recency watchlists.
- [x] `list_watchlists`
- [ ] `merge_watchlists`
- [ ] `move_watchlist_items`
- [ ] `move_watchlist_parents`
- [ ] `remove_watchlist_items`
- [ ] `remove_watchlist_parents`
- [x] `reorder_lineups` (`#264`): replaces the complete 0-indexed rank order of all lineups atomically and rejects incomplete or duplicate reference lists.
- [x] `reorder_watchlist_items`
- [x] `search_media`
- [x] `search_watchlists`
- [x] `set_lineup_watchlists` (`#264`): replaces all configured watchlist memberships of a custom lineup atomically; rejects automatic lineups as `forbidden` and duplicate/missing watchlists as `validation_error`.
- [x] `set_watchlist_items_watched` (`#261`): ordered per-entry results, explicit `isWatched`, quiet `updateWatchlistRecency: false`, and `watched_updated` for both a change and a repeat. Wrong field types reject the whole call before any entry runs.
- [ ] `set_watchlist_order`
- [x] `skip_watchlists` (`#262`): ordered per-entry results for an unpaused skip, a paused `validation_error`, and a missing `not_found`. An empty array or a non-positive id rejects the whole call before any skip. Pause and resume stay on the web routes.
- [x] `update_lineups` (`#264`): ordered independent batch rename/enablement updates; forbids automatic lineup renames atomically and validates custom names.
- [x] `update_watchlists`

## Provider inventory at the baseline

Sources: `src/features/search/search/MediaSearch.server.ts`, `src/server/providers/*`, `src/shared/media/UnifiedMedia.ts`, and `src/features/watchlists/add/*`. Game, book, and comic search return `provider_unavailable` without HTTP. Additions for those providers return `provider_not_configured` when the key is empty and `provider_unavailable` when a key is present, still without calling the provider. Anime and manga stay unsupported. No live provider was called.

- [x] TMDB movies and TV (`#269`): fixture-backed search paging with HTMX `revealed` continuation that accumulates hits (no Previous/Next pager), hit detail sheet, TV-to-episode expansion, poster paths, missing-key and malformed-body failures, duplicates, `no_new_items`, and partial season failures. Web `/v2/search` and MCP `search_media` / `add_media_to_watchlists`. Live TMDB was not called. Layout was not measured against v1 at `390x844` or `1280x800` for hit cards, so hit-grid visual parity is not claimed. Custom-item creation from search landed in `#259`.
- [ ] RAWG games: configured-key failures, search paging, details, and additions.
- [ ] Google Books: identifiers/ISBNs, authors, optional metadata, search paging, and additions.
- [ ] ComicVine: configured-key failures, volumes/issues, paging, and volume expansion.
- [ ] AniList anime/manga: preserve deliberate unavailable-category outcomes; do not enable the dormant provider adapter simply because its implementation exists.

## PWA inventory at the baseline

Sources: `vite.config.ts`, `src/components/PwaRegistration.ts`, `src/components/PwaUpdatePrompt.tsx`. No v2 PWA port or PWA acceptance is claimed yet.

- [ ] Manifest: Janus name/icons, standalone display, root start URL, pink theme/dark background.
- [ ] Credential-aware service-worker registration, prompt-based updates, and startup update checks.
- [ ] Existing waiting-worker detection, persistent Update toast, reload after activation, and visible/reportable registration/update failures.
- [ ] Existing cache behavior and absent navigation fallback; no new offline-write semantics.
- [ ] Install and update behavior on actual devices, independently of emulated viewport checks.

## Current verification & coverage summary

- **Rust & disposable-SQLite integration (`pnpm run test:v2`):** validates fail-closed startup (including stored `lineups` rows), schema/byte/WAL preservation, bounded locks, reads after v1 writes, v1 reads after v2 writes, Unicode name matching, bound cursors, order-token SHA-256 parity, create/update defaults & timestamps (including Drizzle-matching `updated_at` on create), release↔custom order-mode transitions (tie-breaks, mixed ranked/unranked preservation, atomic rollback, `orderToken`/`nextUnwatched` updates, and `not_custom_mode` rejection), gapped/duplicate/null-rank full renumbering (including opportunistic repair on no-op reorders), mid-write rollback, item metadata tri-state merge patch/boundary parsing/atomic writes/content negotiation (`HX-Trigger`, `303` PRG, `Vary: HX-Request, Accept`)/v1↔v2 round trips, lineup seeding/media-type grouping/custom eligibility/route rendering/HTMX card lifecycle (`v2/tests/lineups.rs`, `v2/tests/lineups_web.rs`, `v2/tests/mcp_lineups.rs`), and shared MCP contract compliance + SQLite `checkRep` + pending 12-tool gating (`v2/tests/mcp_compliance.rs`). Watched-state writes, recency, rollback, and the web/MCP contracts are covered by `v2/tests/watched.rs`. TMDB movie and TV search and additions are covered by fixture transports in `v2/tests/media_search.rs`, `v2/tests/media_add.rs`, `v2/tests/media_tv.rs`, and `v2/tests/search_web.rs`. Custom-item persistence, Unicode episode `parentId`, duplicate/rollback semantics, MCP batch isolation, and web dialog/handoff flows are covered by `v2/tests/custom_add.rs`, `v2/tests/search_web.rs`, and `v2/tests/mcp_media.rs`.
- **Differential & shared-DB stateful MCP gate (`pnpm run test:parity`, `.github/workflows/v2.yml`):** executes [`contracts/mcp-watchlists.json`](../contracts/mcp-watchlists.json) against live v1 and v2 MCP endpoints over identical migrated SQLite fixtures, diffing `tools/list` declarations (metadata + schemas), canonicalized `tools/call` responses (exact `orderToken`, structural cursor payloads, validated timestamps, custom UUIDs, coercion and error envelopes), SQLite `checkRep` invariants and canonicalized post-state diffs after every mutating case, plus interleaved `v1 → v2 → v1 → v2` sequences against a single shared SQLite database.
- **DOM & headless browser suites (`.github/workflows/v2.yml`):**
  - `pnpm run test:v2:dom`: jsdom HTMX swaps, `#watchlist-refresh` OOB edit-dialog reconciliation, optimistic keyboard reorder, drop anchors, swap suppression and row action trigger disabling during drags/saves, failed-save reconciliation, item action menu and `#item-edit-dialog` modal/live `no-referrer` poster preview/date clear/`aria-busy`/draft preservation/focus restoration (including filtered-out fallback), filter/scroll/focus restoration, browse card sizing, watchlist dialog opening, cancel, focus restoration, validation, and pending or error states, watched clicks that send an explicit flag, swap `#watchlist-progress` out of band, and reload the timeline after a 404, and custom-item dialog opening, validation focus, draft error clearing, `#search-dialog` handoff, custom-order syncing, and opener focus restoration (`v2/tests/custom-item-browser.cjs`).
  - `pnpm run test:v2:browser` with `PLAYWRIGHT_BROWSERS=chromium,webkit`: `dialog-layout-browser.cjs` viewport containment, `layout-browser.cjs` against `v2/tests/v1-layout-baseline.json` at `390x844` and `1280x800`, `watchlists-home-browser.cjs` at `320x568`, `390x844`, `768x1024`, and `1280x800`, and `reorder-lifecycle-browser.cjs` (`<watchlist-reorder>` upgrade, inner-fragment swap, stale-listener cleanup).
- **Explicit non-v1 additions:** the watchlist search bar on `/v2/watchlists` is a v2 addition (no v1 home equivalent) and is not claimed as v1 parity.
- **Outstanding acceptance gates (not yet claimed):** deployed write verification, Cloudflare Access-authenticated external web/MCP client checks, real-browser pointer/touch drag parity, physical iOS/Android device checks, full PWA verification, resource measurements, and final owner acceptance.
