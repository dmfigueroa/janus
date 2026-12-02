# Contributing

Coding standards for Janus across **v1** (`src/`, React + TanStack Start + Chakra UI) and **v2** (`v2/`, Rust + Axum + Askama + HTMX + vanilla ES modules/CSS). File structure, ownership, and dependency rules live in [`ARCHITECTURE.md`](ARCHITECTURE.md) and [`v2/README.md`](v2/README.md).

## 1. Prefer Declarative Over Imperative Code

- Express UI state, layout, visibility, focusability, and entry/exit motion in HTML attributes, HTMX declarations, and CSS (`:has()`, `@starting-style`, `transition-behavior: allow-discrete`, `<dialog closedby>`, `popover`, `commandfor`, `autofocus`) before reaching for JavaScript DOM mutations or imperative animations.
- Prefer pure functions, computed values, and declarative collection pipelines (`map`, `filter`, `flatMap`, `some`, `find`, `forEach`, Rust iterators) over manual `for`/`while` loops, in-place accumulation, or imperative field-by-field DOM scraping.
- Model multi-step client lifecycles with an explicit state/phase enum rather than overlapping boolean flags (`busy` + `dragging`).
- Own shared UI surfaces (such as `#notification` and `#request-error` in `v2/static/notifications.js`) in one module with direct function calls rather than synchronizing parallel writers through ad-hoc custom events.
- **Parameter destructuring (enforced by `pnpm run lint` / CI via `tools/oxlint/PreferParameterDestructuring.js`):** when a function immediately object-destructures one object parameter in its body, put that destructure in the parameter list instead (`({ watchlistId, media }: Input)`). Rebuild the object at a call site if a callee still needs the whole value.

## 2. Use Rust and Library Features Instead of Rolling Your Own

- **Rust & crates (`v2/`):**
  - Prefer standard traits (`From`/`Into`, `Default`, `TryFrom`), iterator combinators, and `?` error propagation. Keep `.unwrap()` and `.expect()` out of production code.
  - Use Askama compile-time composition (`#[template(source = ...)]`, `{% include %}`, blocks, filters) to assemble page vs. fragment responses instead of threading runtime boolean switches through page structs and templates.
  - Use Axum extractors/response types, `serde` derives, `sea-orm`/`sqlx` typed queries, and `rmcp` SDK primitives instead of manual parsing, string-building, or ad-hoc protocol glue.
  - Apply the `rust-best-practices` skill as the baseline for all `v2/` Rust changes.
- **HTMX & browser APIs (`v2/`):**
  - Express request transport, concurrency, loading indicators, disabled controls, and out-of-band updates with HTMX attributes (`hx-get`/`hx-post`, `hx-sync`, `hx-swap-oob`, `hx-select-oob`, `hx-indicator`, `hx-disabled-elt`, `hx-trigger`) instead of custom transport wrappers or manual state bookkeeping.
  - Prefer built-in browser APIs (`AbortController` listener signals, `form.reset()`, `CSS.escape()`, `URLSearchParams`, `FormData`, `ElementInternals.states`) and checked-in libraries (`Sortable`, Open Props) over custom reimplementations.

## 3. Write Modern JS and CSS

- Consult the `modern-web-guidance` skill before authoring or refactoring HTML, CSS, or client-side JS so newly shipped platform APIs and fallbacks stay current.
- **JavaScript:**
  - Load all first-party v2 scripts as ES modules (`<script type="module">`) with `<script type="importmap">` bare specifiers (`@janus/*`).
  - Scope stateful behaviors in Light DOM custom elements and tear down listeners with `AbortController` in `disconnectedCallback()` so pages survive bfcache navigation (avoid `pagehide` teardown).
  - Register listeners explicitly 1-by-1 with string literals (`addEventListener("event", handler)`), escape dynamic selector values with `CSS.escape()`, and prefer optional chaining (`?.`) and nullish coalescing (`??`).
- **CSS:**
  - Prefer modern selectors and scoping (`@scope`, `:has()`, `:is()`, `:where()`, `:not()`), logical properties (`inset-inline`, `margin-inline-start`), and individual transform properties (`translate`, `scale`).
  - Animate element entry and exit declaratively with `@starting-style` and a separate `transition-behavior: allow-discrete` declaration (never inside the `transition` shorthand), paired with `@media (prefers-reduced-motion: reduce)` and `@media (hover: hover) and (pointer: fine)`.
  - Use relative units and `:root` / Open Props semantic tokens instead of raw literals or JavaScript-driven animations (such as `element.animate()` for standard transitions).

## 4. JSX Rendering (v1)

- **Component-owned JSX (enforced by `pnpm run lint` / CI via `tools/oxlint/ComponentRendering.js`):**
  - JSX must be created in the direct return tree of a named PascalCase component. Do not store JSX in variables or return it from rendering helpers and callbacks.
  - JSX children must be values, elements, or conditional expressions rather than function calls. Compute scalar display values before the return and extract rendered subtrees into named components.
  - When reducing cyclomatic complexity in a component, extract a meaningful named component instead of moving render decisions into a value-returning helper.
  - Touching a legacy TSX file requires resolving its component-rendering violations without forcing a repository-wide migration.
- Keep JSX declarative and rendering-only. Move complex parsing, transformation, and branching into component logic or a child component. Components over 50 lines must be placed in their own adjacent file.
