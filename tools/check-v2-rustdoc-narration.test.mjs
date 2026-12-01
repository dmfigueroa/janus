import { describe, expect, it } from "vitest";
import { checkNarrationRatchet, findNarrationComments } from "./check-v2-rustdoc-narration.mjs";

describe("V2 rustdoc narration ratchet", () => {
  it("flags the PR #443 CardAction / receipt one-liners that /no-comments deleted", () => {
    const pastMistake = `
/// Watch Now card action. Skip leaves items unwatched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardAction {
    Watched,
    Skip,
}

/// Positions captured so a card action can be undone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardReceipt {
    pub watchlist_id: i64,
}

/// Whether Watch Now may offer this watchlist.
pub fn eligible() -> bool {
    true
}
`;
    const hits = findNarrationComments("v2/src/features/watchlists/write.rs", pastMistake);
    expect(hits.map((hit) => hit.text)).toEqual([
      "Watch Now card action. Skip leaves items unwatched.",
      "Positions captured so a card action can be undone.",
      "Whether Watch Now may offer this watchlist.",
    ]);
  });

  it("exempts short constraint docs and an explicit Constraint: prefix", () => {
    const kept = `
/// Empty wins, then completed, then paused. Everything else stays in rotation.
pub enum WatchlistLifecycle {
    Empty,
}

/// Constraint: pause stamps once; resume clears without shifting rotation.
pub fn resume() {}

/// Applies filters to one typed detail snapshot.
///
/// # Errors
///
/// Returns [\`askama::Error\`] when a template cannot be rendered.
pub fn render() -> Result<(), askama::Error> {
    Ok(())
}
`;
    expect(findNarrationComments("v2/src/features/watchlists/summary.rs", kept)).toEqual([]);
  });

  it("fails when the tree gains more short restating docs than the baseline", () => {
    const hits = Array.from({ length: 110 }, (_, index) => ({
      filePath: "v2/src/features/watchlists/write.rs",
      line: index + 1,
      text: "Narration",
      item: "pub struct Example;",
    }));
    const violations = checkNarrationRatchet(hits, 109);
    expect(violations[0]).toContain("110");
    expect(violations[0]).toContain("baseline 109");
  });

  it("asks to lower the baseline after a cleanup reduces the count", () => {
    const violations = checkNarrationRatchet([], 109);
    expect(violations[0]).toContain("Lower NARRATION_BASELINE");
  });
});
