import { describe, expect, it } from "vitest";
import { computeCustomOrderInsertion } from "@/features/watchlists/add/InsertionOrder";

describe("computeCustomOrderInsertion beginning batches", () => {
  it("puts the later release first, matching repeated index-0 splices", () => {
    const result = computeCustomOrderInsertion({
      existingItems: [],
      pendingItems: [
        {
          watchlistId: 1,
          tmdbId: "earlier",
          source: "tmdb",
          mediaType: "movie",
          title: "Earlier",
          releaseDate: "2020-01-01",
        },
        {
          watchlistId: 1,
          tmdbId: "later",
          source: "tmdb",
          mediaType: "movie",
          title: "Later",
          releaseDate: "2024-05-01",
        },
      ],
      insertionPosition: "beginning",
    });

    expect(result).not.toBeNull();
    expect(result && "failure" in result).toBe(false);
    if (!result || "failure" in result) return;

    const orderedTitles = result.inserts.map((insert) => {
      const pending = result.pendingItems.find((item) => item.pendingIndex === insert.pendingIndex);
      return pending?.title;
    });
    expect(orderedTitles).toEqual(["Later", "Earlier"]);
    expect(result.inserts.map((insert) => insert.rank)).toEqual([1, 2]);
  });
});
