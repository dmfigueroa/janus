import { asc, eq } from "drizzle-orm";
import { describe, expect, it, vi } from "vitest";
import { captureServerLogs } from "@test/support/LogCapture";
import { installMcpHarness } from "@test/support/McpHarness";

describe("MCP write tools", () => {
  const mcp = installMcpHarness();

  it("keeps successful removal results around an unexpected batch failure", async () => {
    const removal = await import("@/features/watchlists/remove/RemoveFromWatchlist.server");
    const operation = vi
      .spyOn(removal, "removeWatchlistItemMutation")
      .mockResolvedValueOnce({ success: true, removedCount: 1, message: "Removed." })
      .mockRejectedValueOnce(new Error("sensitive failure detail"))
      .mockResolvedValueOnce({ success: true, removedCount: 0, message: "Already removed." });
    const logs = captureServerLogs();
    try {
      const result = await mcp.client.callTool({
        name: "remove_watchlist_items",
        arguments: {
          removals: [1, 2, 3].map((watchlistItemId) => ({ watchlistId: 1, watchlistItemId })),
        },
      });
      expect(result.isError).not.toBe(true);
      expect(result.structuredContent).toMatchObject({
        results: [
          { index: 0, success: true, code: "removed", affectedCount: 1 },
          { index: 1, success: false, code: "internal_error" },
          { index: 2, success: true, code: "removed", affectedCount: 0 },
        ],
      });
      expect(JSON.stringify(result)).not.toContain("sensitive failure detail");
      expect(logs).toContainEqual(
        expect.objectContaining({
          requestId: "mcp-test-request",
          event: "mcp.batch.operation_failed",
          tool: "remove_watchlist_items",
          index: 1,
          operationCount: 3,
          outcome: "internal_error",
          durationMs: expect.any(Number),
        }),
      );
      expect(logs).toContainEqual(
        expect.objectContaining({
          error: expect.objectContaining({ message: "sensitive failure detail" }),
        }),
      );
      expect(operation).toHaveBeenCalledTimes(3);
    } finally {
      operation.mockRestore();
    }
  });

  it("merges watchlists atomically through the MCP batch contract", async () => {
    const { watchlists, watchlistItems } = await import("@/db/Schema");
    const [target, source, newSource] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values([
        { name: "Merge target", itemOrderMode: "custom" },
        { name: "Merge source" },
        { name: "New target source" },
      ])
      .returning();
    await mcp.database
      .getDb()
      .insert(watchlistItems)
      .values([
        {
          watchlistId: target.id,
          tmdbId: "merge-shared",
          source: "tmdb",
          mediaType: "movie",
          title: "Shared",
          customRank: 1,
          isWatched: false,
        },
        {
          watchlistId: source.id,
          tmdbId: "merge-shared",
          source: "tmdb",
          mediaType: "movie",
          title: "Shared",
          isWatched: true,
        },
        {
          watchlistId: source.id,
          tmdbId: "merge-other",
          source: "tmdb",
          mediaType: "movie",
          title: "Other",
        },
        {
          watchlistId: newSource.id,
          tmdbId: "new-target-item",
          source: "tmdb",
          mediaType: "movie",
          title: "New target item",
        },
      ]);
    const tool = (await mcp.client.listTools()).tools.find(
      (entry) => entry.name === "merge_watchlists",
    );
    expect(tool?.annotations).toMatchObject({ readOnlyHint: false, destructiveHint: true });
    expect(tool?.description).toContain("deleted");
    const result = await mcp.client.callTool({
      name: "merge_watchlists",
      arguments: {
        merges: [
          { sourceWatchlistIds: [source.id], targetWatchlistId: target.id },
          { sourceWatchlistIds: [newSource.id, 99999999], newWatchlistName: "Must not exist" },
          { sourceWatchlistIds: [newSource.id], newWatchlistName: "New merged target" },
          {
            sourceWatchlistIds: [target.id],
            targetWatchlistId: target.id,
            newWatchlistName: "Invalid",
          },
          { sourceWatchlistIds: [target.id], targetWatchlistId: "invalid" },
          { sourceWatchlistIds: [target.id], newWatchlistName: "   " },
        ],
      },
    });
    expect(result.structuredContent).toMatchObject({
      results: [
        {
          index: 0,
          success: true,
          targetWatchlistId: target.id,
          deletedSourceWatchlistIds: [source.id],
        },
        { index: 1, success: false, code: "not_found" },
        {
          index: 2,
          success: true,
          targetWatchlistId: expect.any(Number),
          deletedSourceWatchlistIds: [newSource.id],
        },
        { index: 3, success: false, code: "validation_error" },
        { index: 4, success: false, code: "validation_error" },
        { index: 5, success: false, code: "validation_error" },
      ],
    });
    const items = await mcp.database
      .getDb()
      .select()
      .from(watchlistItems)
      .where(eq(watchlistItems.watchlistId, target.id))
      .orderBy(asc(watchlistItems.customRank));
    expect(items.map((item) => [item.title, item.isWatched])).toEqual([
      ["Shared", true],
      ["Other", false],
    ]);
    const remaining = await mcp.database.getDb().select().from(watchlists);
    expect(remaining.map((entry) => entry.id)).not.toContain(source.id);
    expect(remaining.map((entry) => entry.id)).not.toContain(newSource.id);
    expect(remaining.map((entry) => entry.name)).not.toContain("Must not exist");
    const newTarget = remaining.find((entry) => entry.name === "New merged target");
    expect(newTarget).toBeDefined();
    expect(
      await mcp.database
        .getDb()
        .select()
        .from(watchlistItems)
        .where(eq(watchlistItems.watchlistId, newTarget!.id)),
    ).toMatchObject([{ title: "New target item" }]);
  });

  it("rolls back target changes when source deletion fails", async () => {
    const { watchlists, watchlistItems } = await import("@/db/Schema");
    const [target, source, beforeSource, afterSource] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values([
        { name: "Rollback target" },
        { name: "Rollback source" },
        { name: "Before failure" },
        { name: "After failure" },
      ])
      .returning();
    await mcp.database.getDb().insert(watchlistItems).values({
      watchlistId: source.id,
      tmdbId: "rollback-item",
      source: "tmdb",
      mediaType: "movie",
      title: "Rollback item",
    });
    const { sql } = await import("drizzle-orm");
    mcp.database
      .getDb()
      .run(
        sql.raw(
          `CREATE TRIGGER prevent_merge_delete BEFORE DELETE ON watchlists WHEN OLD.id = ${source.id} BEGIN SELECT RAISE(ABORT, 'test deletion failure'); END`,
        ),
      );
    try {
      const result = await mcp.client.callTool({
        name: "merge_watchlists",
        arguments: {
          merges: [
            { sourceWatchlistIds: [beforeSource.id], newWatchlistName: "Before merged" },
            { sourceWatchlistIds: [source.id], targetWatchlistId: target.id },
            { sourceWatchlistIds: [afterSource.id], newWatchlistName: "After merged" },
          ],
        },
      });
      expect(result.isError).not.toBe(true);
      expect(result.structuredContent).toMatchObject({
        results: [
          { index: 0, success: true, code: "merged", deletedSourceWatchlistIds: [beforeSource.id] },
          {
            index: 1,
            success: false,
            code: "internal_error",
            message: "The merge failed. No changes were made for this operation.",
          },
          { index: 2, success: true, code: "merged", deletedSourceWatchlistIds: [afterSource.id] },
        ],
      });
      const remainingWatchlists = await mcp.database.getDb().select().from(watchlists);
      expect(remainingWatchlists.map((entry) => entry.id)).not.toContain(beforeSource.id);
      expect(remainingWatchlists.map((entry) => entry.id)).not.toContain(afterSource.id);
      expect(remainingWatchlists.map((entry) => entry.name)).toEqual(
        expect.arrayContaining(["Before merged", "After merged"]),
      );
      expect(
        await mcp.database
          .getDb()
          .select()
          .from(watchlistItems)
          .where(eq(watchlistItems.watchlistId, target.id)),
      ).toHaveLength(0);
      expect(
        await mcp.database
          .getDb()
          .select()
          .from(watchlistItems)
          .where(eq(watchlistItems.watchlistId, source.id)),
      ).toHaveLength(1);
      expect(
        await mcp.database.getDb().select().from(watchlists).where(eq(watchlists.id, source.id)),
      ).toHaveLength(1);
    } finally {
      mcp.database.getDb().run(sql.raw("DROP TRIGGER prevent_merge_delete"));
    }
  });

  it("creates a watchlist through the ordered batch lifecycle contract", async () => {
    const tools = await mcp.client.listTools();
    const createWatchlists = tools.tools.find((tool) => tool.name === "create_watchlists");

    expect(createWatchlists).toMatchObject({
      name: "create_watchlists",
      annotations: { readOnlyHint: false, destructiveHint: false },
    });
    expect(createWatchlists?.inputSchema).toMatchObject({
      properties: { watchlists: { type: "array" } },
    });

    const result = await mcp.client.callTool({
      name: "create_watchlists",
      arguments: {
        watchlists: [
          { name: "MCP created", description: "Created through MCP", itemOrderMode: "custom" },
        ],
      },
    });

    expect(result.isError).not.toBe(true);
    expect(result.structuredContent).toMatchObject({
      results: [
        {
          index: 0,
          success: true,
          code: "created",
          message: "Watchlist created.",
          watchlist: {
            id: expect.any(Number),
            name: "MCP created",
            description: "Created through MCP",
            itemOrderMode: "custom",
          },
        },
      ],
    });
  });

  it("returns ordered structured validation failures without rolling back valid creates", async () => {
    const result = await mcp.client.callTool({
      name: "create_watchlists",
      arguments: {
        watchlists: [{ name: "Valid beside invalid" }, { description: "Name is missing" }],
      },
    });

    expect(result.isError).not.toBe(true);
    expect(result.structuredContent).toMatchObject({
      results: [
        {
          index: 0,
          success: true,
          code: "created",
          watchlist: { name: "Valid beside invalid" },
        },
        {
          index: 1,
          success: false,
          code: "validation_error",
          message: "Name is required",
        },
      ],
    });
  });

  it("updates each requested watchlist independently and preserves input order", async () => {
    const { watchlists } = await import("@/db/Schema");
    const [watchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "MCP update", description: "Before update", itemOrderMode: "release" })
      .returning();
    const tools = await mcp.client.listTools();
    const updateWatchlists = tools.tools.find((tool) => tool.name === "update_watchlists");

    expect(updateWatchlists).toMatchObject({
      name: "update_watchlists",
      annotations: { readOnlyHint: false, destructiveHint: false },
    });

    const result = await mcp.client.callTool({
      name: "update_watchlists",
      arguments: {
        watchlists: [
          {
            watchlistId: watchlist.id,
            name: "MCP updated",
            description: "After update",
            itemOrderMode: "custom",
          },
          {
            watchlistId: 999_999,
            name: "Missing",
            itemOrderMode: "release",
          },
        ],
      },
    });

    expect(result.isError).not.toBe(true);
    expect(result.structuredContent).toMatchObject({
      results: [
        {
          index: 0,
          success: true,
          code: "updated",
          message: "Watchlist updated.",
          watchlistId: watchlist.id,
        },
        {
          index: 1,
          success: false,
          code: "not_found",
          message: "Watchlist not found.",
          watchlistId: 999_999,
        },
      ],
    });

    const [updatedWatchlist] = await mcp.database
      .getDb()
      .select()
      .from(watchlists)
      .where(eq(watchlists.id, watchlist.id));
    expect(updatedWatchlist).toMatchObject({
      name: "MCP updated",
      description: "After update",
      itemOrderMode: "custom",
    });
  });

  it("deletes requested watchlists without rolling back unrelated operations", async () => {
    const { watchlists } = await import("@/db/Schema");
    const [watchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "MCP deletion" })
      .returning();
    const tools = await mcp.client.listTools();
    const deleteWatchlists = tools.tools.find((tool) => tool.name === "delete_watchlists");

    expect(deleteWatchlists).toMatchObject({
      name: "delete_watchlists",
      annotations: { readOnlyHint: false, destructiveHint: true },
    });
    expect(deleteWatchlists?.description).toContain("Permanently");

    const result = await mcp.client.callTool({
      name: "delete_watchlists",
      arguments: { watchlistIds: [watchlist.id, 999_999] },
    });

    expect(result.isError).not.toBe(true);
    expect(result.structuredContent).toMatchObject({
      results: [
        {
          index: 0,
          success: true,
          code: "deleted",
          message: "Watchlist deleted.",
          watchlistId: watchlist.id,
        },
        {
          index: 1,
          success: false,
          code: "not_found",
          message: "Watchlist not found.",
          watchlistId: 999_999,
        },
      ],
    });

    const deletedWatchlists = await mcp.database
      .getDb()
      .select()
      .from(watchlists)
      .where(eq(watchlists.id, watchlist.id));
    expect(deletedWatchlists).toEqual([]);
  });

  it("skips requested watchlists with Janus's existing recency behavior", async () => {
    const { watchlists } = await import("@/db/Schema");
    const [watchlist, pausedWatchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values([
        { name: "MCP skip", lastWatchedAt: "2000-01-01 00:00:00" },
        {
          name: "MCP paused skip",
          pausedAt: "2024-06-01 00:00:00",
          lastWatchedAt: "2000-01-01 00:00:00",
        },
      ])
      .returning();
    const tools = await mcp.client.listTools();
    const skipWatchlists = tools.tools.find((tool) => tool.name === "skip_watchlists");

    expect(skipWatchlists).toMatchObject({
      name: "skip_watchlists",
      annotations: { readOnlyHint: false, destructiveHint: false },
    });

    const result = await mcp.client.callTool({
      name: "skip_watchlists",
      arguments: { watchlistIds: [watchlist.id, pausedWatchlist.id, 999_999] },
    });

    expect(result.isError).not.toBe(true);
    expect(result.structuredContent).toMatchObject({
      results: [
        {
          index: 0,
          success: true,
          code: "skipped",
          message: "Watchlist skipped.",
          watchlistId: watchlist.id,
        },
        {
          index: 1,
          success: false,
          code: "validation_error",
          message: "Paused watchlists cannot be skipped.",
          watchlistId: pausedWatchlist.id,
        },
        {
          index: 2,
          success: false,
          code: "not_found",
          message: "Watchlist not found.",
          watchlistId: 999_999,
        },
      ],
    });

    const [skippedWatchlist] = await mcp.database
      .getDb()
      .select()
      .from(watchlists)
      .where(eq(watchlists.id, watchlist.id));
    expect(skippedWatchlist?.lastWatchedAt).not.toBe("2000-01-01 00:00:00");
    const [unchangedPaused] = await mcp.database
      .getDb()
      .select()
      .from(watchlists)
      .where(eq(watchlists.id, pausedWatchlist.id));
    expect(unchangedPaused?.lastWatchedAt).toBe("2000-01-01 00:00:00");
  });

  it("edits watchlist item metadata through an ordered batch contract", async () => {
    const { watchlistItems, watchlists } = await import("@/db/Schema");
    const [watchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "MCP item edits" })
      .returning();
    const [item] = await mcp.database
      .getDb()
      .insert(watchlistItems)
      .values({
        watchlistId: watchlist.id,
        tmdbId: "edit-item",
        source: "tmdb",
        mediaType: "movie",
        title: "Old title",
        releaseDate: "2024-01-01",
        posterPath: "/old-poster.jpg",
      })
      .returning();

    const tools = await mcp.client.listTools();
    const editWatchlistItems = tools.tools.find((tool) => tool.name === "edit_watchlist_items");

    expect(editWatchlistItems).toMatchObject({
      name: "edit_watchlist_items",
      annotations: { readOnlyHint: false, destructiveHint: false },
    });
    expect(editWatchlistItems?.description).toContain("title, release date, and poster image");
    expect(editWatchlistItems?.inputSchema).toMatchObject({
      properties: { edits: { type: "array" } },
    });

    const result = await mcp.client.callTool({
      name: "edit_watchlist_items",
      arguments: {
        edits: [
          {
            watchlistId: watchlist.id,
            watchlistItemId: item.id,
            title: "Edited title",
            releaseDate: "2025-02-03",
            posterImage: "https://images.example.com/edited.jpg",
          },
        ],
      },
    });

    expect(result.isError).not.toBe(true);
    expect(result.structuredContent).toMatchObject({
      results: [
        {
          index: 0,
          success: true,
          code: "edited",
          message: "Watchlist item edited.",
          watchlistId: watchlist.id,
          watchlistItemId: item.id,
        },
      ],
    });

    const [persisted] = await mcp.database
      .getDb()
      .select()
      .from(watchlistItems)
      .where(eq(watchlistItems.id, item.id));
    expect(persisted).toMatchObject({
      title: "Edited title",
      releaseDate: "2025-02-03",
      posterPath: "https://images.example.com/edited.jpg",
    });
  });

  it("preserves batch order across mixed edit outcomes", async () => {
    const { watchlistItems, watchlists } = await import("@/db/Schema");
    const [watchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "MCP edit partial" })
      .returning();
    const [item] = await mcp.database
      .getDb()
      .insert(watchlistItems)
      .values({
        watchlistId: watchlist.id,
        tmdbId: "edit-partial",
        source: "tmdb",
        mediaType: "movie",
        title: "Valid edit target",
      })
      .returning();

    const result = await mcp.client.callTool({
      name: "edit_watchlist_items",
      arguments: {
        edits: [
          {
            watchlistId: watchlist.id,
            watchlistItemId: item.id,
            title: "Changed",
            releaseDate: "2024-01-01",
            posterImage: null,
          },
          {
            watchlistId: watchlist.id,
            watchlistItemId: 999_999,
            title: "Missing",
            releaseDate: null,
            posterImage: null,
          },
          {
            watchlistId: watchlist.id,
            watchlistItemId: item.id,
            title: "   ",
            releaseDate: null,
            posterImage: null,
          },
          {
            watchlistId: watchlist.id,
            watchlistItemId: item.id,
            title: "Bad poster",
            releaseDate: null,
            posterImage: "not-a-url",
          },
        ],
      },
    });

    expect(result.isError).not.toBe(true);
    expect(result.structuredContent).toMatchObject({
      results: [
        { index: 0, success: true, code: "edited", watchlistItemId: item.id },
        {
          index: 1,
          success: false,
          code: "not_found",
          message: "Watchlist item not found.",
          watchlistItemId: 999_999,
        },
        { index: 2, success: false, code: "validation_error" },
        { index: 3, success: false, code: "validation_error" },
      ],
    });

    const [persisted] = await mcp.database
      .getDb()
      .select()
      .from(watchlistItems)
      .where(eq(watchlistItems.id, item.id));
    expect(persisted?.title).toBe("Changed");
  });

  it("sets explicit watched state through an ordered batch contract", async () => {
    const { watchlistItems, watchlists } = await import("@/db/Schema");
    const [watchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "MCP watched state", lastWatchedAt: null })
      .returning();
    const [item] = await mcp.database
      .getDb()
      .insert(watchlistItems)
      .values({
        watchlistId: watchlist.id,
        tmdbId: "watched-item",
        source: "tmdb",
        mediaType: "movie",
        title: "Watchable",
        isWatched: false,
      })
      .returning();

    const tools = await mcp.client.listTools();
    const setWatched = tools.tools.find((tool) => tool.name === "set_watchlist_items_watched");

    expect(setWatched).toMatchObject({
      name: "set_watchlist_items_watched",
      annotations: { readOnlyHint: false, destructiveHint: false },
    });
    expect(setWatched?.inputSchema).toMatchObject({
      properties: { updates: { type: "array" } },
    });

    const result = await mcp.client.callTool({
      name: "set_watchlist_items_watched",
      arguments: {
        updates: [
          { watchlistItemId: item.id, isWatched: true },
          { watchlistItemId: item.id, isWatched: false },
        ],
      },
    });

    expect(result.isError).not.toBe(true);
    expect(result.structuredContent).toMatchObject({
      results: [
        { index: 0, success: true, code: "watched_updated", watchlistItemId: item.id },
        { index: 1, success: true, code: "watched_updated", watchlistItemId: item.id },
      ],
    });

    const [persisted] = await mcp.database
      .getDb()
      .select()
      .from(watchlistItems)
      .where(eq(watchlistItems.id, item.id));
    expect(persisted?.isWatched).toBe(false);
  });

  it("rejects a watched-state update without an explicit isWatched flag", async () => {
    const { watchlistItems, watchlists } = await import("@/db/Schema");
    const [watchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "MCP watched validation" })
      .returning();
    const [item] = await mcp.database
      .getDb()
      .insert(watchlistItems)
      .values({
        watchlistId: watchlist.id,
        tmdbId: "watched-validation",
        source: "tmdb",
        mediaType: "movie",
        title: "Needs state",
      })
      .returning();

    const result = await mcp.client.callTool({
      name: "set_watchlist_items_watched",
      arguments: { updates: [{ watchlistItemId: item.id }] },
    });

    expect(result.isError).not.toBe(true);
    expect(result.structuredContent).toMatchObject({
      results: [
        {
          index: 0,
          success: false,
          code: "validation_error",
          message: "watchlistItemId and isWatched are required.",
          watchlistItemId: item.id,
        },
      ],
    });
    const [persisted] = await mcp.database
      .getDb()
      .select()
      .from(watchlistItems)
      .where(eq(watchlistItems.id, item.id));
    expect(persisted?.isWatched).toBe(false);
  });

  it("returns ordered watched-state outcomes for missing items", async () => {
    const result = await mcp.client.callTool({
      name: "set_watchlist_items_watched",
      arguments: {
        updates: [
          { watchlistItemId: 999_999, isWatched: true },
          { watchlistItemId: 999_998, isWatched: false },
        ],
      },
    });

    expect(result.isError).not.toBe(true);
    expect(result.structuredContent).toMatchObject({
      results: [
        {
          index: 0,
          success: false,
          code: "not_found",
          message: "Item not found.",
          watchlistItemId: 999_999,
        },
        {
          index: 1,
          success: false,
          code: "not_found",
          message: "Item not found.",
          watchlistItemId: 999_998,
        },
      ],
    });
  });

  it("discovers distinct remove item and parent tools with destructive annotations", async () => {
    const tools = await mcp.client.listTools();
    const removeItems = tools.tools.find((tool) => tool.name === "remove_watchlist_items");
    const removeParents = tools.tools.find((tool) => tool.name === "remove_watchlist_parents");

    expect(removeItems).toMatchObject({
      name: "remove_watchlist_items",
      annotations: { readOnlyHint: false, destructiveHint: true },
    });
    expect(removeItems?.description).toContain("single item");
    expect(removeItems?.description).toContain("remove_watchlist_parents");
    expect(removeItems?.inputSchema).toMatchObject({
      properties: { removals: { type: "array" } },
    });
    const removeItemsInput = removeItems?.inputSchema;
    const removeItemsProperties = (
      removeItemsInput as {
        properties?: { removals?: { items?: { properties?: Record<string, unknown> } } };
      }
    ).properties?.removals?.items?.properties;
    expect(removeItemsProperties).toMatchObject({
      watchlistId: { type: "integer" },
      watchlistItemId: { type: "integer" },
    });
    expect(removeItemsProperties).not.toHaveProperty("parentId");
    expect(removeItems?.outputSchema).toMatchObject({
      properties: { results: { type: "array" } },
    });

    expect(removeParents).toMatchObject({
      name: "remove_watchlist_parents",
      annotations: { readOnlyHint: false, destructiveHint: true },
    });
    expect(removeParents?.description).toContain("parent");
    expect(removeParents?.description).toContain("remove_watchlist_items");
    expect(removeParents?.inputSchema).toMatchObject({
      properties: { removals: { type: "array" } },
    });
    const removeParentsInput = removeParents?.inputSchema;
    const removeParentsProperties = (
      removeParentsInput as {
        properties?: { removals?: { items?: { properties?: Record<string, unknown> } } };
      }
    ).properties?.removals?.items?.properties;
    expect(removeParentsProperties).toMatchObject({
      watchlistId: { type: "integer" },
      parentId: { type: "string" },
    });
    expect(removeParentsProperties).not.toHaveProperty("watchlistItemId");
    expect(removeParents?.outputSchema).toMatchObject({
      properties: { results: { type: "array" } },
    });
  });

  it("removes a single watchlist item without removing its siblings", async () => {
    const { watchlistItems, watchlists } = await import("@/db/Schema");
    const [watchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "MCP item removal" })
      .returning();
    const [target, sibling] = await mcp.database
      .getDb()
      .insert(watchlistItems)
      .values([
        {
          watchlistId: watchlist.id,
          tmdbId: "remove-target",
          source: "tmdb",
          mediaType: "movie",
          title: "Target",
        },
        {
          watchlistId: watchlist.id,
          tmdbId: "remove-sibling",
          source: "tmdb",
          mediaType: "movie",
          title: "Sibling",
        },
      ])
      .returning();

    const result = await mcp.client.callTool({
      name: "remove_watchlist_items",
      arguments: { removals: [{ watchlistId: watchlist.id, watchlistItemId: target.id }] },
    });

    expect(result.isError).not.toBe(true);
    expect(result.structuredContent).toMatchObject({
      results: [
        {
          index: 0,
          success: true,
          code: "removed",
          watchlistId: watchlist.id,
          watchlistItemId: target.id,
          affectedCount: 1,
        },
      ],
    });

    const remaining = await mcp.database
      .getDb()
      .select({ id: watchlistItems.id })
      .from(watchlistItems)
      .where(eq(watchlistItems.watchlistId, watchlist.id));
    expect(remaining.map((row) => row.id)).toEqual([sibling.id]);
  });

  it("preserves batch order across item removals and treats stale repeats as success", async () => {
    const { watchlistItems, watchlists } = await import("@/db/Schema");
    const [watchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "MCP item removal partial" })
      .returning();
    const [target] = await mcp.database
      .getDb()
      .insert(watchlistItems)
      .values({
        watchlistId: watchlist.id,
        tmdbId: "remove-partial",
        source: "tmdb",
        mediaType: "movie",
        title: "Partial target",
      })
      .returning();

    const result = await mcp.client.callTool({
      name: "remove_watchlist_items",
      arguments: {
        removals: [
          { watchlistId: watchlist.id, watchlistItemId: target.id },
          { watchlistId: watchlist.id, watchlistItemId: target.id },
          { watchlistId: watchlist.id },
        ],
      },
    });

    expect(result.isError).not.toBe(true);
    expect(result.structuredContent).toMatchObject({
      results: [
        { index: 0, success: true, code: "removed", affectedCount: 1 },
        { index: 1, success: true, code: "removed", affectedCount: 0 },
        {
          index: 2,
          success: false,
          code: "validation_error",
          message: "watchlistId and watchlistItemId are required.",
          affectedCount: 0,
        },
      ],
    });
  });

  it("removes a whole parent group and affects only the selected parent in the watchlist", async () => {
    const { watchlistItems, watchlists } = await import("@/db/Schema");
    const [watchlist, otherWatchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values([{ name: "MCP parent removal" }, { name: "MCP parent removal other" }])
      .returning();
    await mcp.database
      .getDb()
      .insert(watchlistItems)
      .values([
        {
          watchlistId: watchlist.id,
          tmdbId: "episode-a",
          source: "tmdb",
          mediaType: "episode",
          title: "Pilot",
          parentId: "tmdb:series-a",
          parentTitle: "Series A",
        },
        {
          watchlistId: watchlist.id,
          tmdbId: "episode-b",
          source: "tmdb",
          mediaType: "episode",
          title: "Finale",
          parentId: "tmdb:series-a",
          parentTitle: "Series A",
        },
        {
          watchlistId: watchlist.id,
          tmdbId: "episode-c",
          source: "tmdb",
          mediaType: "episode",
          title: "Pilot",
          parentId: "tmdb:series-b",
          parentTitle: "Series B",
        },
        {
          watchlistId: otherWatchlist.id,
          tmdbId: "episode-d",
          source: "tmdb",
          mediaType: "episode",
          title: "Pilot",
          parentId: "tmdb:series-a",
          parentTitle: "Series A",
        },
      ]);

    const result = await mcp.client.callTool({
      name: "remove_watchlist_parents",
      arguments: { removals: [{ watchlistId: watchlist.id, parentId: "tmdb:series-a" }] },
    });

    expect(result.isError).not.toBe(true);
    expect(result.structuredContent).toMatchObject({
      results: [
        {
          index: 0,
          success: true,
          code: "removed",
          watchlistId: watchlist.id,
          parentId: "tmdb:series-a",
          affectedCount: 2,
        },
      ],
    });

    const remainingInWatchlist = await mcp.database
      .getDb()
      .select({ parentId: watchlistItems.parentId, title: watchlistItems.title })
      .from(watchlistItems)
      .where(eq(watchlistItems.watchlistId, watchlist.id));
    expect(remainingInWatchlist.map((row) => row.parentId)).toEqual(["tmdb:series-b"]);

    const remainingInOtherWatchlist = await mcp.database
      .getDb()
      .select({ parentId: watchlistItems.parentId })
      .from(watchlistItems)
      .where(eq(watchlistItems.watchlistId, otherWatchlist.id));
    expect(remainingInOtherWatchlist.map((row) => row.parentId)).toEqual(["tmdb:series-a"]);
  });

  it("preserves batch order across parent removals and reports a stale repeat", async () => {
    const { watchlistItems, watchlists } = await import("@/db/Schema");
    const [watchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "MCP parent removal partial" })
      .returning();
    await mcp.database.getDb().insert(watchlistItems).values({
      watchlistId: watchlist.id,
      tmdbId: "episode-e",
      source: "tmdb",
      mediaType: "episode",
      title: "Pilot",
      parentId: "tmdb:series-c",
      parentTitle: "Series C",
    });

    const result = await mcp.client.callTool({
      name: "remove_watchlist_parents",
      arguments: {
        removals: [
          { watchlistId: watchlist.id, parentId: "tmdb:series-c" },
          { watchlistId: watchlist.id, parentId: "tmdb:series-c" },
          { watchlistId: watchlist.id },
        ],
      },
    });

    expect(result.isError).not.toBe(true);
    expect(result.structuredContent).toMatchObject({
      results: [
        { index: 0, success: true, code: "removed", parentId: "tmdb:series-c", affectedCount: 1 },
        { index: 1, success: true, code: "removed", parentId: "tmdb:series-c", affectedCount: 0 },
        {
          index: 2,
          success: false,
          code: "validation_error",
          message: "watchlistId and parentId are required.",
          affectedCount: 0,
        },
      ],
    });
  });
});
