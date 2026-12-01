import { eq } from "drizzle-orm";
import { describe, expect, it } from "vitest";
import { watchlistItems, watchlists } from "@/db/Schema";
import { installMcpHarness, type McpHarness } from "@test/support/McpHarness";

describe("MCP batch entry isolation", () => {
  const mcp = installMcpHarness();

  it("processes a valid delete beside a non-positive watchlist id", async () => {
    const watchlist = await insertWatchlist(mcp, "Isolation delete");
    const result = await mcp.client.callTool({
      name: "delete_watchlists",
      arguments: { watchlistIds: [watchlist.id, 0] },
    });
    const results = readBatchResults(result);
    expect(results[0]).toMatchObject({
      index: 0,
      success: true,
      code: "deleted",
      watchlistId: watchlist.id,
    });
    expect(results[1]).toMatchObject({ index: 1, success: false, code: "validation_error" });
    expect(await watchlistRow(mcp, watchlist.id)).toBeUndefined();
  });

  it("processes a valid skip beside a negative watchlist id", async () => {
    const watchlist = await insertWatchlist(mcp, "Isolation skip", "2000-01-01 00:00:00");
    const result = await mcp.client.callTool({
      name: "skip_watchlists",
      arguments: { watchlistIds: [watchlist.id, -1] },
    });
    const results = readBatchResults(result);
    expect(results[0]).toMatchObject({
      index: 0,
      success: true,
      code: "skipped",
      watchlistId: watchlist.id,
    });
    expect(results[1]).toMatchObject({ index: 1, success: false, code: "validation_error" });
    expect((await watchlistRow(mcp, watchlist.id))?.lastWatchedAt).not.toBe("2000-01-01 00:00:00");
  });

  it("processes a valid media addition beside an anchor missing referenceItemId", async () => {
    const watchlist = await insertWatchlist(mcp, "Isolation add");
    const result = await mcp.client.callTool({
      name: "add_media_to_watchlists",
      arguments: {
        additions: [
          {
            watchlistId: watchlist.id,
            provider: "tmdb",
            providerId: "550",
            mediaType: "movie",
          },
          {
            watchlistId: watchlist.id,
            provider: "tmdb",
            providerId: "551",
            mediaType: "movie",
            insertionPosition: "before",
          },
        ],
      },
    });
    const results = readBatchResults(result);
    expect(results[0]).toMatchObject({ index: 0 });
    expect(typeof results[0]?.code).toBe("string");
    expect(results[1]).toMatchObject({
      index: 1,
      success: false,
      code: "validation_error",
      message: expect.stringContaining("referenceItemId"),
    });
  });

  it("keeps a valid watched update beside a string watchlist item id", async () => {
    const watchlist = await insertWatchlist(mcp, "Isolation watched");
    const item = await insertItem(mcp, watchlist.id, "Isolation watched item");
    const result = await mcp.client.callTool({
      name: "set_watchlist_items_watched",
      arguments: {
        updates: [
          { watchlistItemId: item.id, isWatched: true },
          { watchlistItemId: "bad", isWatched: true },
        ],
      },
    });
    const results = readBatchResults(result);
    expect(results[0]).toMatchObject({
      index: 0,
      success: true,
      code: "watched_updated",
      watchlistItemId: item.id,
    });
    expect(results[1]).toMatchObject({ index: 1, success: false, code: "validation_error" });
    expect(results[1]).not.toHaveProperty("watchlistItemId");
    expect((await itemRow(mcp, item.id))?.isWatched).toBe(true);
  });

  it("keeps a valid item removal beside a string watchlist item id", async () => {
    const watchlist = await insertWatchlist(mcp, "Isolation remove");
    const item = await insertItem(mcp, watchlist.id, "Isolation remove item");
    const result = await mcp.client.callTool({
      name: "remove_watchlist_items",
      arguments: {
        removals: [
          { watchlistId: watchlist.id, watchlistItemId: item.id },
          { watchlistId: watchlist.id, watchlistItemId: "bad" },
        ],
      },
    });
    const results = readBatchResults(result);
    expect(results[0]).toMatchObject({
      index: 0,
      success: true,
      code: "removed",
      watchlistId: watchlist.id,
      watchlistItemId: item.id,
    });
    expect(results[1]).toMatchObject({
      index: 1,
      success: false,
      code: "validation_error",
      watchlistId: watchlist.id,
    });
    expect(results[1]).not.toHaveProperty("watchlistItemId");
    expect(await itemRow(mcp, item.id)).toBeUndefined();
  });
});

function readResultText(content: unknown) {
  if (!Array.isArray(content)) return "";
  const first = content[0];
  if (!first || typeof first !== "object" || !("text" in first)) return "";
  return typeof first.text === "string" ? first.text : "";
}

function readBatchResults(result: unknown) {
  if (!result || typeof result !== "object") throw new Error("Batch tool returned no results");
  const text = "content" in result ? readResultText(result.content) : "";
  if (("isError" in result && result.isError === true) || text.includes("-32602")) {
    throw new Error(text);
  }
  const content = "structuredContent" in result ? result.structuredContent : undefined;
  if (!content || typeof content !== "object" || !("results" in content)) {
    throw new Error("Batch tool returned no results");
  }
  const results = content.results;
  if (!Array.isArray(results)) throw new Error("Batch tool returned no results");
  expect(results).toHaveLength(2);
  return results as Array<Record<string, unknown>>;
}

async function insertWatchlist(mcp: McpHarness, name: string, lastWatchedAt?: string) {
  const [watchlist] = await mcp.database
    .getDb()
    .insert(watchlists)
    .values({ name, lastWatchedAt })
    .returning();
  return watchlist;
}

function watchlistRow(mcp: McpHarness, watchlistId: number) {
  return mcp.database
    .getDb()
    .select()
    .from(watchlists)
    .where(eq(watchlists.id, watchlistId))
    .then((rows) => rows[0]);
}

async function insertItem(mcp: McpHarness, watchlistId: number, title: string) {
  const [item] = await mcp.database
    .getDb()
    .insert(watchlistItems)
    .values({
      watchlistId,
      tmdbId: title,
      source: "tmdb",
      mediaType: "movie",
      title,
    })
    .returning();
  return item;
}

function itemRow(mcp: McpHarness, itemId: number) {
  return mcp.database
    .getDb()
    .select()
    .from(watchlistItems)
    .where(eq(watchlistItems.id, itemId))
    .then((rows) => rows[0]);
}
