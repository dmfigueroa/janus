# Contributing

Janus uses Rust, Askama, HTMX and vanilla ES modules at the repository root.
File structure and ownership rules live in [`docs/application.md`](docs/application.md).

## Core Principles

1. **Prefer declarative over imperative code.**
   - In JS/TS, favor pure functions, array pipelines (`map`, `filter`, `reduce`, `find`), lookup tables/maps over deep `if`/`else` chains or nested ternaries (`no-nested-ternary`, `max-depth: 3`, `complexity <= 8`), and module-level functions over stateful god-classes.
   - In Rust, favor iterator combinators, `#[derive(Serialize, Deserialize)]`, `?` propagation over a single error enum, and shared transaction/response helpers over repeated procedural loops or nested `Result<Result<T, E1>, E2>`.
   - In HTML/HTMX/CSS, move behavior out of JS whenever markup or CSS owns it (`hx-sync` on a stable host element to serialize list-replacing swaps, `hx-disabled-elt` for in-flight disabling, paired hidden/checkbox inputs for boolean form submits, CSS `:has()`, `.htmx-request` states, native `<dialog>`/`popover`/`commandfor`).
2. **Use Rust and library features instead of rolling your own.**
   - Use standard traits (`FromStr`, `Display`, `TryFrom`, `IntoResponse`), `serde` derives, `form_urlencoded`, and Axum extractors (`FormOrJson`, `Path`, `Query`) instead of writing manual percent-decoders, `serde_json::Value` field walking, or ad-hoc header/body parsers.
   - Use existing repo transport primitives (`ResponseFormat`, `FormOrJson`, `with_api_vary`, `see_other`) instead of duplicating content negotiation per handler.
   - Keep every Rust source module under `300` code lines (enforced by `pnpm run check:v2-rust-size` alongside `[lints.clippy]` in `Cargo.toml`) and split by responsibility (domain rules, transaction writes, HTTP reads, forms/mutations, payloads, response mapping, MCP schemas/dispatch).
3. **Write modern JS and CSS.**
   - In `static/`, use ES modules, `AbortController` (`{ signal }`) for event teardown instead of mirrored `removeEventListener` lists, private class fields (`#field`) in Light DOM custom elements when encapsulating local subtree state, and one cohesive responsibility per file (no `*-helpers.js` / `*-utils.js` grab-bags; enforced by `pnpm run check:v2-frontend`).
   - In `static/app.css`, use `:has()`, `@scope`, `display: contents`, Open Props and Janus `:root` tokens, and relative units. Do not mirror CSS state with JS classes (`.is-selected`, manual `.hidden` toggles) when `:has()` or `.htmx-request` can express it directly.

## Parameter destructuring

When a function immediately object-destructures a parameter, put that destructure
in its parameter list. `pnpm run lint` enforces this for JavaScript through
`tools/oxlint/PreferParameterDestructuring.js`.
