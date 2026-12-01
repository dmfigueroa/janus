# Contributing

Coding style for Janus **v1** (`src/`, React + TanStack Start + Chakra UI). File structure, ownership, and dependency rules live in [`ARCHITECTURE.md`](ARCHITECTURE.md). Janus **v2** conventions are in [`v2/README.md`](v2/README.md).

## JSX Rendering

- **Component-owned JSX (enforced by `pnpm run lint` / CI via `tools/oxlint/ComponentRendering.js`):**
  - JSX must be created in the direct return tree of a named PascalCase component. Do not store JSX in variables or return it from rendering helpers and callbacks.
  - JSX children must be values, elements, or conditional expressions rather than function calls. Compute scalar display values before the return and extract rendered subtrees into named components.
  - When reducing cyclomatic complexity in a component, extract a meaningful named component instead of moving render decisions into a value-returning helper.
  - Touching a legacy TSX file requires resolving its component-rendering violations without forcing a repository-wide migration.
- Keep JSX declarative and rendering-only. Move complex parsing, transformation, and branching into component logic or a child component. Components over 50 lines must be placed in their own adjacent file.

## Declarative & Functional Style

- Prefer declarative and functional code over imperative code.
- Prefer array methods (`map`, `filter`, `reduce`, `find`), computed values, pure functions, declarative pipelines, and module-level constants/functions over class-based state.
- Avoid manual `for`/`while` loops where array methods are clearer, mutating state in place, and procedural accumulation.
- **Parameter destructuring (enforced by `pnpm run lint` / CI via `tools/oxlint/PreferParameterDestructuring.js`):** when a function immediately object-destructures one object parameter in its body, put that destructure in the parameter list instead (`({ watchlistId, media }: Input)`). Rebuild the object at a call site if a callee still needs the whole value.
