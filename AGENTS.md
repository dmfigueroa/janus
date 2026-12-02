# AGENTS

## Docs Map

Read the relevant on-demand document before exploring or modifying an area:

- **v1 (`src/`) architecture, file placement, and TanStack Start boundaries:** [`ARCHITECTURE.md`](ARCHITECTURE.md).
- **Repo-wide coding standards (declarative style, Rust/library features, modern JS/CSS, v1 JSX):** [`CONTRIBUTING.md`](CONTRIBUTING.md).
- **v2 (`v2/`) routes, module ownership, setup, checks, tests, and visual parity rules:** [`v2/README.md`](v2/README.md).
- **v2 parity baseline, checklist, and UI mapping:** [`v2/PARITY.md`](v2/PARITY.md) and [`v2/V1-UI-MAP.md`](v2/V1-UI-MAP.md).
- **Container deployment, v1/v2 coexistence, and demo seeding:** [`deploy/README.md`](deploy/README.md).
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
- Run v2 Rust tests with `pnpm run test:v2`, which uses the wrapper and forwards arguments to `cargo test --locked`. Run `cargo test` directly only through `bash tools/pinned-node.sh cargo test --manifest-path v2/Cargo.toml --locked`. If setting `JANUS_TEST_NODE` manually, point it at `bash tools/pinned-node.sh node -p process.execPath`.

## Docker Build Context

- Both images build from the repository root as context (`Dockerfile` for v1, `v2/Dockerfile` for v2; `deploy/compose.yaml` spells this as `context: ..`). They share the single root `.dockerignore`, so changes to either Dockerfile or `.dockerignore` affect both builds.
- `v2/`, `test/` and `tools/` must stay in the build context: v2 builds from `v2/`, and v1's `tsc` step typechecks every `*.ts`/`*.tsx` file, including `test/` and `tools/`.
- `v2/target` must stay ignored in `.dockerignore`: v2 copies `v2/` sources wholesale, so Rust build output left in the context would bloat and invalidate the build.

## Git Conventions

Agents should commit and push work frequently without explicit user request, and create branches/PRs instead of working on `main`. Never commit or push directly to `main`.

- On a feature branch: commit and push after completing a meaningful unit of work (one commit per logical change, not per edit). Do not wait for an explicit user request.
- On `main`: create a conventional feature branch (e.g. `feat/watchlists-write-boundary`, `fix/search-pagination`), commit and push frequently, and open a PR when ready.
- Use conventional branch names, commit messages (`type(scope): summary` or `type: summary`), and PR titles. Prefer `feat`, `fix`, `refactor`, `chore`, `docs`, `test`, `build`.
- Open PRs as ready for review by default; create draft PRs only when explicitly requested.
- **Never use `--no-verify` or `--no-gpg-sign` or any flag that bypasses git hooks.** Diagnose and fix hook failures instead of skipping them.

## Database Migrations

- Never edit `drizzle/*.sql` files directly.
- Always generate SQL migrations and snapshot updates through the Drizzle CLI from schema changes.

## Naming

- Write out full words. Avoid abbreviations like `tx` (use `transaction`), `itemToInsertValues` (use `extractItemFields` or `itemAsInsertValues`), `err` (use `error`), `cb` (use `callback`), etc.
- Parameter and variable names should be readable without domain context (`item` is fine in a watchlist context; `tx` is not).

## GitHub & Task Clarity

- Never use WebFetch or curl to access the GitHub API directly; use the `gh` CLI with `--repo dmfigueroa/janus` (see [`docs/agents/issue-tracker.md`](docs/agents/issue-tracker.md)).
- Never infer context or make assumptions when requirements are unclear; ask the user for clarification before proceeding.
- When working on a GitHub issue, fetch the full issue details first (including parent PRDs and blocking dependencies) before planning implementation.
- When feedback arrives as a screenshot, restate the target element and intended change before editing, then implement that restatement rather than a larger redesign. Ask when the screenshot does not make the target element or kind of change clear (styling, layout, interaction); a request that already names both proceeds without confirmation.

## Coding Standards

Follow [`CONTRIBUTING.md`](CONTRIBUTING.md) across v1 and v2:

1. **Prefer declarative over imperative code:** Express UI state, layout, and entry/exit motion in HTML, HTMX, and CSS (`:has()`, `@starting-style`, `transition-behavior: allow-discrete`, `<dialog>`, `popover`, `commandfor`) before writing JS DOM mutations. Use functional/iterator pipelines, explicit state enums, and single-owner modules (such as `@janus/notifications`) over manual loops, scattered boolean flags, field-by-field DOM scraping, or custom-event sync between parallel writers.
2. **Use Rust and library features instead of rolling your own:** In `v2/` Rust, use standard traits (`From`/`Into`, `Default`), iterator combinators, `?` error propagation (no `.unwrap()`/`.expect()` in production), Askama template composition (`#[template(source = ...)]` / `{% include %}`) over runtime boolean flags, and Axum/`serde`/`sea-orm` primitives. On the frontend, lean on HTMX (`hx-sync`, `hx-swap-oob`, `hx-select-oob`, `hx-indicator`, `hx-disabled-elt`) and native browser APIs (`AbortController`, `CSS.escape`, `form.reset()`) instead of custom wrappers.
3. **Write modern JS and CSS:** Consult the `modern-web-guidance` skill before authoring or refactoring HTML, CSS, or client JS. Use ES modules with import maps, Light DOM custom elements with `AbortController` teardown in `disconnectedCallback` (not `pagehide`), modern CSS selectors/scoping (`@scope`, `:has()`, `:is()`, `:where()`), logical properties, individual `translate`/`scale`, `@starting-style` + separate `transition-behavior: allow-discrete`, and semantic `:root`/Open Props tokens.

## V2 Rust

Before writing new Rust or reviewing Rust changes under `v2/`, load the `rust-best-practices` skill and apply it as the review baseline. If that skill is unavailable, work from Apollo's upstream handbook at <https://github.com/apollographql/rust-best-practices> instead and say which source you used.

## V2 Frontend

- All first-party V2 browser JavaScript is loaded as ES modules.
- Prefer native HTML and CSS (`<dialog closedby="any">`, `commandfor` / `command="request-close"`, `popover="auto"` + `popovertarget`, CSS `:placeholder-shown`, `:has()`, `autofocus`) over custom JS reimplementations or browser fallbacks.
- Register DOM listeners explicitly 1-by-1 (`target.addEventListener("event", handler)` / `removeEventListener`); do not pack event/handler pairs into arrays or loops.
- Use relative units and Open Props tokens for spacing, type and sizing. Add fixed units only where the browser requires them, such as hairline borders.
- Before changing V2 visuals or making any layout/parity claim, follow the local preview, screenshot comparison, and `390x844`/`1280x800` measurement rules in [`v2/README.md`](v2/README.md); never use a remote preview deployment as the development loop.
- A new V2 affordance needs a V1 counterpart (confirmed via [`v2/V1-UI-MAP.md`](v2/V1-UI-MAP.md) and [`v2/PARITY.md`](v2/PARITY.md)) or an explicit user request. In review, treat an unrequested control, glyph, or interaction without a V1 counterpart as a defect to remove.
- Do not hide interactive card controls with `opacity: 0` under `@media (hover: hover)` unless the v1 counterpart is hover-revealed. Watch/Skip rotation actions stay visible; the overflow menu trigger may hover-reveal like v1.
- Keep a `///` / `//!` comment only when it records a constraint names and types cannot carry (v1 quirk, ordering invariant, coexistence). Delete short comments that restate the next item.
- Use HTMX for all v2 browser HTTP requests (`hx-*` attributes). Drag-and-drop and keyboard handlers may update request values and dispatch custom DOM events consumed by `hx-trigger` (clearing temporary `hx-vals` after the request). Do not use `htmx.ajax`, `fetch`, or standalone `XMLHttpRequest` for frontend requests. Frontend requests must consume server-rendered HTML while backend endpoints preserve JSON support for API callers through content negotiation.
- Keep `<meta name="htmx-config" content='{"disableInheritance":true}' />` in [`v2/templates/layout.html`](v2/templates/layout.html), and list every pre-rendered sibling `<dialog>` `<form id="...">` in `#watchlist-refresh`'s `hx-select-oob` (or load it on demand into an empty `<form>` shell).

## Rule Enforcement Table

| Rule                                                                                                                                                                                                                               | Enforced by                                                                                                                                                       |
| ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| First-party V2 JS loaded as ES modules                                                                                                                                                                                             | `pnpm run check:v2-modules` (`tools/check-v2-module-boundaries.mjs`, CI `Quality Checks`)                                                                         |
| Native `<dialog closedby="any">` / `commandfor` (no `closedBy` JS fallbacks)                                                                                                                                                       | Single native pattern in `watchlist-dialog.js` & `item-edit-dialog.js` + `pnpm run check:v2-frontend` (CI `Quality Checks`)                                       |
| Explicit 1-by-1 `addEventListener` / `removeEventListener` with string literals                                                                                                                                                    | `pnpm run check:v2-frontend` (`tools/check-v2-frontend.mjs`, CI `Quality Checks`)                                                                                 |
| HTMX-only V2 browser HTTP requests (no `fetch`, `htmx.ajax`, `XMLHttpRequest`)                                                                                                                                                     | `pnpm run check:v2-frontend` (`tools/check-v2-frontend.mjs`, CI `Quality Checks`)                                                                                 |
| HTMX `disableInheritance: true` and OOB refresh for pre-rendered sibling `<dialog>` forms                                                                                                                                          | `v2/templates/layout.html` + `pnpm run check:v2-frontend` (CI `Quality Checks`)                                                                                   |
| Relative CSS units (no `px`, no `transition: all`, no `0.0625rem` borders, no duplicate selectors)                                                                                                                                 | `pnpm run lint:css` (`.stylelintrc.cjs`, CI `Quality Checks`)                                                                                                     |
| Janus semantic tokens over bare rem/ms that already have `:root` counterparts (`--control-size-lg`, radii, type, motion)                                                                                                           | `pnpm run check:v2-css-tokens` (`tools/check-v2-css-tokens.mjs`, CI `Quality Checks`)                                                                             |
| JS/TS lint, file size (`<=200` lines), formatting, and typecheck                                                                                                                                                                   | `oxlint .`, `pnpm run format:check`, `pnpm run typecheck` (pre-commit/pre-push hooks, CI `Quality Checks`)                                                        |
| Component-owned JSX (named component return tree, no call-expression children)                                                                                                                                                     | `pnpm run lint` via `oxlint` (`tools/oxlint/ComponentRendering.js`, CI `Quality Checks`)                                                                          |
| Prefer parameter-list object destructuring over binding then immediate `const { … } = input`                                                                                                                                       | `pnpm run lint` via `oxlint` (`tools/oxlint/PreferParameterDestructuring.js`, CI `Quality Checks`)                                                                |
| `ARCHITECTURE.md` skill mappings stay valid                                                                                                                                                                                        | `pnpm run check:agents` (`tools/check-agent-skill-mappings.mjs`, CI `Quality Checks`)                                                                             |
| Pinned Node version (`>=24.12 <26`)                                                                                                                                                                                                | `package.json` `engines`, `.tool-versions`, `tools/pinned-node.sh`                                                                                                |
| Rust formatting, clippy, SQLite/HTTP/MCP/DOM/browser parity                                                                                                                                                                        | `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings`, `pnpm run test:v2`, `pnpm run test:v2:dom`, CI `v2.yml` Playwright (`chromium,webkit`) |
| Shared Docker build context and Dockerfile linting                                                                                                                                                                                 | `tools/lint-dockerfiles.sh` (pre-commit), CI `V1 Docker Image`, `Rust Docker Image`, `Dockerfile Lint`                                                            |
| Every `v2/templates/*.html` (except harness-only allowlist) listed in `v2/V1-UI-MAP.md`                                                                                                                                            | `pnpm run check:v2-ui-map` (`tools/check-v2-ui-map.mjs`, CI `Quality Checks`)                                                                                     |
| Committed `v2/src/database/v1-schema.json` matches a fresh v1 capture                                                                                                                                                              | `pnpm run check:v1-schema` (`tools/check-v1-schema.mjs`, CI `Quality Checks`)                                                                                     |
| Judgment calls (declarative style, Rust/library idioms, modern JS/CSS, V1 UI parity screenshots, hover-vs-always-visible controls, rustdoc narration vs constraints, Rust skill review, `drizzle/*.sql` via Drizzle CLI, `gh` CLI) | Code review and agent workflow (`CONTRIBUTING.md`, `modern-web-guidance`, `rust-best-practices`)                                                                  |
