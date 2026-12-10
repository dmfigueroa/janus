import { describe, expect, it } from "vitest";
import { checkWatchlistUpdates } from "./check-v2-rust-invariants.mjs";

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
    expect(additionViolations[0]).toContain("update_watchlist_statement");
    expect(additionViolations[0]).toContain("updated_at = CURRENT_TIMESTAMP");
    expect(watchedViolations).toHaveLength(1);
    expect(watchedViolations[0]).toContain("update_watchlist_statement");
  });

  it("allows UPDATE watchlists inside the single owner storage.rs", () => {
    const owner = `format!("UPDATE watchlists SET {set_clause} WHERE {where_clause}")`;
    expect(checkWatchlistUpdates("features/watchlists/storage.rs", owner)).toEqual([]);
  });
});
