import { describe, expect, it } from "vitest";
import {
  checkComposeProviderKeys,
  checkIntegrationTestLayout,
  checkWatchlistUpdates,
  extractProviderEnvKeys,
} from "./check-v2-rust-invariants.mjs";

describe("V2 watchlist update timestamp invariants", () => {
  it("rejects raw UPDATE watchlists SQL from PR #403 and PR #420", () => {
    const additionMistake = `
      transaction.execute_raw(statement(
        "UPDATE watchlists SET last_item_added_at = CURRENT_TIMESTAMP WHERE id = ?",
        vec![watchlist_id.into()],
      )).await?;
    `;
    const watchedMistake = `
      transaction.execute_raw(statement(
        &format!("UPDATE watchlists SET last_watched_at={NEXT_ROTATION_POSITION} WHERE id=?"),
        vec![watchlist_id.into()],
      )).await?;
    `;
    const additionViolations = checkWatchlistUpdates(
      "features/watchlists/addition/persist.rs",
      additionMistake,
    );
    const watchedViolations = checkWatchlistUpdates("features/watchlists/write.rs", watchedMistake);
    expect(additionViolations).toHaveLength(1);
    expect(additionViolations[0]).toContain("update_watchlists");
    expect(additionViolations[0]).toContain("updated_at = CURRENT_TIMESTAMP");
    expect(watchedViolations).toHaveLength(1);
    expect(watchedViolations[0]).toContain("update_watchlists");
  });

  it("rejects direct SeaORM watchlists updates outside storage.rs", () => {
    const directEntityUpdate = `
      watchlists::Entity::update_many()
        .col_expr(watchlists::Column::Name, Expr::val("Renamed"))
        .exec(transaction).await?;
    `;
    const violations = checkWatchlistUpdates("features/watchlists/write.rs", directEntityUpdate);
    expect(violations).toHaveLength(1);
    expect(violations[0]).toContain("update_watchlists");
  });

  it("allows watchlist updates inside the single owner storage.rs", () => {
    const owner = `watchlists::Entity::update_many().col_expr(watchlists::Column::UpdatedAt, Expr::current_timestamp())`;
    expect(checkWatchlistUpdates("features/watchlists/storage.rs", owner)).toEqual([]);
  });
});

describe("V2 provider key forwarding in deploy/compose.yaml", () => {
  it("rejects provider keys missing from services.v2.environment as in PR #457 and PR #458", () => {
    const providerKeys = extractProviderEnvKeys([
      'api_key: ApiKey::Environment("TMDB_API_KEY")',
      'api_key: ApiKey::Environment("RAWG_API_KEY")',
      'api_key: ApiKey::Environment("GOOGLE_BOOKS_API_KEY")',
      'api_key: ApiKey::Environment("COMICVINE_API_KEY")',
    ]);
    const pastCompose = `services:\n  v1:\n    environment:\n      TMDB_API_KEY: \${TMDB_API_KEY:-}\n      RAWG_API_KEY: \${RAWG_API_KEY:-}\n      GOOGLE_BOOKS_API_KEY: \${GOOGLE_BOOKS_API_KEY:-}\n      COMICVINE_API_KEY: \${COMICVINE_API_KEY:-}\n  v2:\n    environment:\n      DATABASE_URL: /app/storage/sqlite.db\n      TMDB_API_KEY: \${TMDB_API_KEY:-}\n    volumes:\n      - database:/app/storage\n`;
    const violations = checkComposeProviderKeys(providerKeys, pastCompose);
    expect(violations).toHaveLength(3);
    expect(violations[0]).toContain("RAWG_API_KEY");
    expect(violations[1]).toContain("GOOGLE_BOOKS_API_KEY");
    expect(violations[2]).toContain("COMICVINE_API_KEY");
    expect(violations[0]).toContain("services.v2.environment");
  });

  it("passes when every ApiKey::Environment key is forwarded to services.v2.environment", () => {
    const fixedCompose = `services:\n  v2:\n    environment:\n      TMDB_API_KEY: \${TMDB_API_KEY:-}\n      RAWG_API_KEY: \${RAWG_API_KEY:-}\n    volumes:\n      - database:/app/storage\n`;
    expect(checkComposeProviderKeys(["TMDB_API_KEY", "RAWG_API_KEY"], fixedCompose)).toEqual([]);
  });
});

describe("V2 single integration test crate layout", () => {
  it("rejects top-level tests/*.rs files that would compile extra test binaries", () => {
    const violations = checkIntegrationTestLayout([
      "integration",
      "htmx-browser.cjs",
      "watched.rs",
      "browse.rs",
    ]);
    expect(violations).toHaveLength(2);
    expect(violations[0]).toContain("tests/browse.rs");
    expect(violations[1]).toContain("tests/watched.rs");
    expect(violations[0]).toContain("tests/integration/main.rs");
  });

  it("allows tests/integration/ alongside JS test suites", () => {
    expect(checkIntegrationTestLayout(["integration", "htmx-browser.cjs"])).toEqual([]);
  });
});
