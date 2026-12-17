# AGENTS

## Docs Map

Read the relevant on-demand document before exploring or modifying an area:

- **Coding standards (declarative style, Rust/library reuse, modern JS/CSS):** [`CONTRIBUTING.md`](CONTRIBUTING.md).
- **Application routes, module ownership, setup, checks, and tests:** [`docs/application.md`](docs/application.md).
- **Container deployment and database storage:** root [`README.md`](README.md) Self-host section. Optional local Compose samples live in [`deploy/compose.yaml`](deploy/compose.yaml) and [`deploy/compose.build.yaml`](deploy/compose.build.yaml).
- **Cloudflare Access Managed OAuth and MCP contracts:** [`docs/mcp.md`](docs/mcp.md).
- **Domain glossary and ADRs:** [`CONTEXT.md`](CONTEXT.md) and [`docs/agents/domain.md`](docs/agents/domain.md).
- **GitHub issue tracker CLI conventions and triage labels:** [`docs/agents/issue-tracker.md`](docs/agents/issue-tracker.md).

Apply the target structure to new code and touched areas. Do not do broad drive-by reorganizations unless the user asks for them.

## Running Commands

### Devcontainer (primary path)

- Run commands inside the repository devcontainer: start it with `devcontainer up --workspace-folder . --docker-path podman`, then run commands with `devcontainer exec --workspace-folder . --docker-path podman <command>` (for example `pnpm run lint`).
- When using Podman directly, locate the container with `podman ps -a --filter "label=devcontainer.local_folder=$(pwd)"`, confirm it belongs to the current checkout, then run commands with `podman exec --workdir /workspaces/janus <container> <command>`. Never use an unrelated Toolbox or development container.
- If the Dev Container CLI is missing or `devcontainer up` fails, use the host path below instead of retrying the container. Do not use a bare host `node`.
- Enable Corepack (`corepack enable`) or install pnpm matching the `packageManager` field in `package.json`.

### Host toolchain (fallback path)

- Run every host command through `bash tools/pinned-node.sh <command>`, which runs it under the `.tool-versions` Node (`node@24.18.0`) via `mise exec`. For example `bash tools/pinned-node.sh pnpm install --frozen-lockfile`.
- Never run a bare `node` or `pnpm` on the host: the default shell can resolve a newer major such as `26.2.0`, which is outside `engines` (`>=24.12 <26`) and has no `better-sqlite3` prebuilt binary.
- Run root `bash tools/pinned-node.sh pnpm install --frozen-lockfile` once per checkout before v2 tests and never borrow another checkout's `node_modules`.
- Run v2 Rust tests with `pnpm run test:v2`, which uses the wrapper and forwards arguments to `cargo test --locked`. Run `cargo test` directly only through `bash tools/pinned-node.sh cargo test --manifest-path Cargo.toml --locked`. If setting `JANUS_TEST_NODE` manually, point it at `bash tools/pinned-node.sh node -p process.execPath`.

## Docker Build Context

- The Rust image builds from the repository root using `Dockerfile` and `.dockerignore`. Optional `deploy/compose.yaml` pulls the published image; `compose.build.yaml` builds it locally.
- `src/`, `templates/`, `static/`, and `pwa/` must stay in the build context.
- `target` must stay ignored in `.dockerignore`: Rust build output left in the context would bloat and invalidate the build.

## Git Conventions

Agents should commit and push work frequently without explicit user request, and create branches/PRs instead of working on `main`. Never commit or push directly to `main`.

- On a feature branch: commit and push after completing a meaningful unit of work (one commit per logical change, not per edit). Do not wait for an explicit user request.
- On `main`: create a conventional feature branch (e.g. `feat/watchlists-write-boundary`, `fix/search-pagination`), commit and push frequently, and open a PR when ready.
- Use conventional branch names, commit messages (`type(scope): summary` or `type: summary`), and PR titles. Prefer `feat`, `fix`, `refactor`, `chore`, `docs`, `test`, `build`.
- Open PRs as ready for review by default; create draft PRs only when explicitly requested.
- **Never use `--no-verify` or `--no-gpg-sign` or any flag that bypasses git hooks.** Diagnose and fix hook failures instead of skipping them.

## Database Migrations

- **V2 owns schema migrations.** Add SeaORM migrations under `src/database/migrate/` and keep `src/database/baseline.sql` as the post-Drizzle-0012 end state. Do not run Drizzle migrate in production boot paths.
- The frozen `baseline.sql` preserves the legacy schema for database upgrades. Do not reintroduce Drizzle migrations.
- Prefer SeaORM entities (`Entity`, `ActiveModel`, `QueryFilter`, `QueryOrder`) and `sea_query` builders for all queries, updates, CTEs, windows, and upserts. Use raw SQL only when the ORM has no equivalent (e.g., SQLite `PRAGMA` statements and `baseline.sql`).

## Naming

- Write out full words. Avoid abbreviations like `tx` (use `transaction`), `itemToInsertValues` (use `extractItemFields` or `itemAsInsertValues`), `err` (use `error`), `cb` (use `callback`), etc.
- Parameter and variable names should be readable without domain context (`item` is fine in a watchlist context; `tx` is not).
- Prefer verbs that match the return type (`load` → owned value, `try_…` → `Option`, `has_…` → `bool`, `select_…` → query builder). Prefer not encoding alternate outcomes in one name (`stage_sole_or_picker`).
- When a function's whole job is producing one type, put that load on the type (`WatchNow::load`). Do not force every read onto an enum; inputs stay free functions or inherent methods on their natural owners (`CooldownCutoff::read`, `summaries_by_ids`).
- Feature `model` modules hold domain types for user-facing or feature concepts (`WatchNow`, `RotationQueue`, `Admission`), not only SeaORM entities. Keep a type’s behavior next to the type (`WatchNow::load` with `WatchNow`); do not leave hollow structs in `model` with impls elsewhere. Persistence shapes stay in `storage` / `entities`.

## GitHub & Task Clarity

- Never use WebFetch or curl to access the GitHub API directly; use the `gh` CLI with `--repo dmfigueroa/janus` (see [`docs/agents/issue-tracker.md`](docs/agents/issue-tracker.md)).
- Never infer context or make assumptions when requirements are unclear; ask the user for clarification before proceeding.
- When working on a GitHub issue, fetch the full issue details first (including parent PRDs and blocking dependencies) before planning implementation.
- When feedback arrives as a screenshot, restate the target element and intended change before editing, then implement that restatement rather than a larger redesign. Ask when the screenshot does not make the target element or kind of change clear (styling, layout, interaction); a request that already names both proceeds without confirmation.

## V2 Rust

Before writing new Rust or reviewing Rust changes under `src/`, load the `rust-best-practices` skill and apply it as the review baseline. If that skill is unavailable, work from Apollo's upstream handbook at <https://github.com/apollographql/rust-best-practices> instead and say which source you used.

## V2 Frontend

- All first-party V2 browser JavaScript is loaded as ES modules.
- Prefer native HTML and CSS (`<dialog closedby="any">`, `commandfor` / `command="request-close"`, `popover="auto"` + `popovertarget`, CSS `:placeholder-shown`, `:has()`, `autofocus`) over custom JS reimplementations or browser fallbacks.
- Register DOM listeners explicitly 1-by-1 (`target.addEventListener("event", handler, { signal })`) and tear them down with `AbortController.abort()` (use `createPageController()` from `@janus/page-events` for page-lifetime listeners so back-forward cache restores stay alive); do not pack event/handler pairs into arrays or loops, and do not mirror them with `removeEventListener`.
- Use relative units and Open Props tokens for spacing, type and sizing. Add fixed units only where the browser requires them, such as hairline borders.
- Do not hide interactive card controls with `opacity: 0` under `@media (hover: hover)`. Watch/Skip rotation actions stay visible; the overflow menu trigger may hover-reveal.
- Keep a `///` / `//!` comment only when it records a constraint names and types cannot carry (ordering invariant, storage quirk, concurrency constraint). Delete short comments that restate the next item.
- Use HTMX for all v2 browser HTTP requests (`hx-*` attributes). Drag-and-drop and keyboard handlers may update request values and dispatch custom DOM events consumed by `hx-trigger` (clearing temporary `hx-vals` after the request). Do not `setAttribute` or `removeAttribute` `hx-get`, `hx-post`, `hx-put`, `hx-patch`, `hx-delete`, `hx-trigger`, `hx-target`, or `hx-swap`; HTMX captures those when it processes an element, so keep them static on a dedicated element. Do not use `htmx.ajax`, `fetch`, or standalone `XMLHttpRequest` for frontend requests. Frontend requests must consume server-rendered HTML while backend endpoints preserve JSON support for API callers through content negotiation.
- Keep `<meta name="htmx-config" content='{"disableInheritance":true}' />` in [`templates/layout.html`](templates/layout.html), and list every pre-rendered sibling `<dialog>` `<form id="...">` in `#watchlist-refresh`'s `hx-select-oob` (or load it on demand into an empty `<form>` shell).

## Rule Enforcement Table

| Rule                                                                                                                                                                                                                                                                                              | Enforced by                                                                                                                                                                                                                                                   |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| First-party V2 JS loaded as ES modules                                                                                                                                                                                                                                                            | `pnpm run check:v2-modules` (`tools/check-v2-module-boundaries.mjs`, CI `Quality Checks`)                                                                                                                                                                     |
| Native `<dialog closedby="any">` / `commandfor` (no `closedBy` JS fallbacks)                                                                                                                                                                                                                      | Native Invoker Commands + shared dialog helpers in `app.js` + `pnpm run check:v2-frontend` (CI `Quality Checks`)                                                                                                                                              |
| Explicit 1-by-1 `addEventListener("event", handler, { signal })` with required `{ signal }` teardown, bfcache-safe `@janus/page-events` `createPageController()` (no unconditional `pagehide` abort or `once`), no mirrored `removeEventListener`, and no `*-helpers.js` / `*-utils.js` grab-bags | `static/page-events.js` + `pnpm run check:v2-frontend` (`tools/check-v2-frontend.mjs`, `tools/check-v2-listeners.mjs`, CI `Quality Checks`)                                                                                                                   |
| HTMX-only V2 browser HTTP requests (no `fetch`, `htmx.ajax`, `XMLHttpRequest`)                                                                                                                                                                                                                    | `pnpm run check:v2-frontend` (`tools/check-v2-frontend.mjs`, CI `Quality Checks`)                                                                                                                                                                             |
| Static `hx-get` / `hx-post` / `hx-put` / `hx-patch` / `hx-delete` / `hx-trigger` / `hx-target` / `hx-swap` in first-party V2 JS (`hx-vals` stays request-time)                                                                                                                                    | `pnpm run check:v2-frontend` (`tools/check-v2-frontend.mjs`, CI `Quality Checks`)                                                                                                                                                                             |
| HTMX `disableInheritance: true` and OOB refresh for pre-rendered sibling `<dialog>` forms                                                                                                                                                                                                         | `templates/layout.html` + `pnpm run check:v2-frontend` (CI `Quality Checks`)                                                                                                                                                                                  |
| Request whose swap target can contain it sets `hx-sync` on that element (`disableInheritance`; `rotations-list.html` `#lineup-reorder:queue all`)                                                                                                                                                 | `pnpm run check:v2-frontend` (`tools/check-v2-frontend.mjs`, CI `Quality Checks`)                                                                                                                                                                             |
| `hx-disabled-elt` must not use `find` (vendored htmx resolves it with `querySelector`, first match only; use `#form-id input, #form-id button` or one wrapping `<fieldset>`)                                                                                                                      | `pnpm run check:v2-frontend` (`tools/check-v2-frontend.mjs`, CI `Quality Checks`)                                                                                                                                                                             |
| Lazy `hx-get` triggers use strict-boolean DOM-state filters instead of `once` so transient failures stay retryable                                                                                                                                                                                | `pnpm run check:v2-frontend` (`tools/check-v2-lazy-triggers.mjs`, CI `Quality Checks`) + `tests/page-events-browser.cjs`                                                                                                                                      |
| Relative CSS units (no `px`, no `transition: all`, no `0.0625rem` borders, no duplicate selectors)                                                                                                                                                                                                | `pnpm run lint:css` (`.stylelintrc.cjs`, CI `Quality Checks`)                                                                                                                                                                                                 |
| Parameter-list object destructuring instead of immediate body destructuring                                                                                                                                                                                                                       | `pnpm run lint` via `tools/oxlint/PreferParameterDestructuring.js`                                                                                                                                                                                            |
| Janus semantic tokens over bare rem/ms that already have `:root` counterparts (`--control-size-lg`, radii, type, motion)                                                                                                                                                                          | `pnpm run check:v2-css-tokens` (`tools/check-v2-css-tokens.mjs`, CI `Quality Checks`)                                                                                                                                                                         |
| JavaScript lint, file size (`<=200` lines), complexity (`<=8` on new V2 JS), `max-depth` (`<=3`), `no-nested-ternary`, formatting, and formatting                                                                                                                                                 | `oxlint .`, `pnpm run format:check`, `pnpm run format:check` (pre-commit/pre-push hooks, CI `Quality Checks`)                                                                                                                                                 |
| Rust module size (`<=300` code lines for new/non-legacy `src/**/*.rs`; frozen ratchet for legacy files)                                                                                                                                                                                           | `pnpm run check:v2-rust-size` (`tools/check-v2-rust-size.mjs`, CI `Quality Checks`)                                                                                                                                                                           |
| Watchlist `UPDATE watchlists` writes route through `storage::update_watchlists` / `stamp_last_added` (always setting `updated_at = CURRENT_TIMESTAMP`), and every `ApiKey::Environment(...)` provider key is forwarded in `deploy/compose.yaml` `services.v2.environment`                         | `src/features/watchlists/storage.rs` + `pnpm run check:v2-rust-invariants` (`tools/check-v2-rust-invariants.mjs`, CI `Quality Checks`)                                                                                                                        |
| Pinned Node version (`>=24.12 <26`)                                                                                                                                                                                                                                                               | `package.json` `engines`, `.tool-versions`, `tools/pinned-node.sh`                                                                                                                                                                                            |
| Rust formatting, idiomatic `[lints.clippy]`, no production `.unwrap()`, ASCII-safe `http::with_hx_trigger` / `htmx_trigger_no_content` / `htmx_notice_response`, and SQLite/HTTP/MCP/DOM/browser regressions                                                                                      | `src/http.rs`, `#![cfg_attr(not(test), warn(clippy::unwrap_used))]` in `src/{lib,main}.rs`, `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings`, `pnpm run test:v2`, `pnpm run test:v2:dom`, CI `v2.yml` Playwright (`chromium,webkit`) |
| Shared Docker build context and Dockerfile linting                                                                                                                                                                                                                                                | `tools/lint-dockerfiles.sh` (pre-commit), CI `Rust Docker Image`, `Dockerfile Lint`                                                                                                                                                                           |
| Judgment calls (hover-vs-always-visible controls, rustdoc narration vs constraints, Rust skill review, v2 SeaORM migrations, `gh` CLI)                                                                                                                                                            | Code review and agent workflow                                                                                                                                                                                                                                |
