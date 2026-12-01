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

  it("allows rustdoc that documents Errors or longer constraint notes", () => {
    const kept = `
/// Applies filters to one typed detail snapshot.
///
/// # Errors
///
/// Returns [\`askama::Error\`] when a template cannot be rendered.
pub fn render() -> Result<(), askama::Error> {
    Ok(())
}

/// Empty wins, then completed, then paused.
/// Paused lists remain configured but drop out of Watch Now.
/// Completion stays derived from item watched flags.
pub enum WatchlistLifecycle {
    Empty,
}
`;
    expect(findNarrationComments("v2/src/features/watchlists/summary.rs", kept)).toEqual([]);
  });

  it("fails when the tree gains more short restating docs than the baseline", () => {
    const hits = Array.from({ length: 146 }, (_, index) => ({
      filePath: "v2/src/features/watchlists/write.rs",
      line: index + 1,
      text: "Narration",
      item: "pub struct Example;",
    }));
    const violations = checkNarrationRatchet(hits, 145);
    expect(violations[0]).toContain("146");
    expect(violations[0]).toContain("baseline 145");
  });

  it("asks to lower the baseline after a cleanup reduces the count", () => {
    const violations = checkNarrationRatchet([], 145);
    expect(violations[0]).toContain("Lower NARRATION_BASELINE");
  });
});
