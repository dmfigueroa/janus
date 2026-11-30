import { eq } from "drizzle-orm";
import { describe, expect, it, vi } from "vitest";
import { installMcpHarness } from "@test/support/McpHarness";

describe("MCP move and anchor tools", () => {
  const mcp = installMcpHarness();

  it("discovers reorder_watchlist_items as consequential with explicit selectors", async () => {
    const tools = await mcp.client.listTools();
    const reorder = tools.tools.find((tool) => tool.name === "reorder_watchlist_items");

    expect(reorder).toMatchObject({
      name: "reorder_watchlist_items",
      annotations: { readOnlyHint: false, destructiveHint: true },
    });
    expect(reorder?.description).toContain("before or after");
    expect(reorder?.description).toContain("custom");
    expect(reorder?.description).toContain("confirm");
    expect(reorder?.inputSchema).toMatchObject({
      properties: { reorders: { type: "array" } },
    });
    const reorderInput = reorder?.inputSchema;
    const reorderProperties = (
      reorderInput as {
        properties?: { reorders?: { items?: { properties?: Record<string, unknown> } } };
      }
    ).properties?.reorders?.items?.properties;
    expect(reorderProperties).toMatchObject({
      watchlistId: { type: "integer" },
      movedItemId: { type: "integer" },
      referenceItemId: { type: "integer" },
      position: { enum: ["before", "after"] },
    });
    expect(reorder?.outputSchema).toMatchObject({
      properties: { results: { type: "array" } },
    });
  });

  it("reorders items before and after a reference and persists the order", async () => {
    const { watchlistItems, watchlists } = await import("@/db/Schema");
    const [watchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "MCP reorder", itemOrderMode: "custom" })
      .returning();
    const [item1, item2, item3, item4] = await mcp.database
      .getDb()
      .insert(watchlistItems)
      .values([
        {
          watchlistId: watchlist.id,
          tmdbId: "r1",
          title: "Item 1",
          mediaType: "movie",
          customRank: 1,
        },
        {
          watchlistId: watchlist.id,
          tmdbId: "r2",
          title: "Item 2",
          mediaType: "movie",
          customRank: 2,
        },
        {
          watchlistId: watchlist.id,
          tmdbId: "r3",
          title: "Item 3",
          mediaType: "movie",
          customRank: 3,
        },
        {
          watchlistId: watchlist.id,
          tmdbId: "r4",
          title: "Item 4",
          mediaType: "movie",
          customRank: 4,
        },
      ])
      .returning();

    const afterResult = await mcp.client.callTool({
      name: "reorder_watchlist_items",
      arguments: {
        reorders: [
          {
            watchlistId: watchlist.id,
            movedItemId: item1.id,
            referenceItemId: item3.id,
            position: "after",
          },
        ],
      },
    });

    expect(afterResult.isError).not.toBe(true);
    expect(afterResult.structuredContent).toMatchObject({
      results: [
        {
          index: 0,
          success: true,
          code: "reordered",
          watchlistId: watchlist.id,
          movedItemId: item1.id,
          referenceItemId: item3.id,
        },
      ],
    });
    await expect(
      mcp.database
        .getDb()
        .select({ id: watchlistItems.id })
        .from(watchlistItems)
        .where(eq(watchlistItems.watchlistId, watchlist.id))
        .orderBy(watchlistItems.customRank),
    ).resolves.toEqual([{ id: item2.id }, { id: item3.id }, { id: item1.id }, { id: item4.id }]);

    const beforeResult = await mcp.client.callTool({
      name: "reorder_watchlist_items",
      arguments: {
        reorders: [
          {
            watchlistId: watchlist.id,
            movedItemId: item4.id,
            referenceItemId: item2.id,
            position: "before",
          },
        ],
      },
    });

    expect(beforeResult.isError).not.toBe(true);
    expect(beforeResult.structuredContent).toMatchObject({
      results: [{ index: 0, success: true, code: "reordered" }],
    });
    await expect(
      mcp.database
        .getDb()
        .select({ id: watchlistItems.id })
        .from(watchlistItems)
        .where(eq(watchlistItems.watchlistId, watchlist.id))
        .orderBy(watchlistItems.customRank),
    ).resolves.toEqual([{ id: item4.id }, { id: item2.id }, { id: item3.id }, { id: item1.id }]);
  });

  it("preserves batch order across reorder anchors and allows partial success", async () => {
    const { watchlistItems, watchlists } = await import("@/db/Schema");
    const [watchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "MCP reorder partial", itemOrderMode: "custom" })
      .returning();
    const [item1, item2] = await mcp.database
      .getDb()
      .insert(watchlistItems)
      .values([
        {
          watchlistId: watchlist.id,
          tmdbId: "p1",
          title: "Item 1",
          mediaType: "movie",
          customRank: 1,
        },
        {
          watchlistId: watchlist.id,
          tmdbId: "p2",
          title: "Item 2",
          mediaType: "movie",
          customRank: 2,
        },
      ])
      .returning();

    const result = await mcp.client.callTool({
      name: "reorder_watchlist_items",
      arguments: {
        reorders: [
          {
            watchlistId: watchlist.id,
            movedItemId: item1.id,
            referenceItemId: item2.id,
            position: "before",
          },
          {
            watchlistId: watchlist.id,
            movedItemId: item1.id,
            referenceItemId: 999_999,
            position: "before",
          },
          {
            watchlistId: watchlist.id,
            movedItemId: 999_998,
            referenceItemId: item2.id,
            position: "before",
          },
          {
            watchlistId: watchlist.id,
            movedItemId: item1.id,
            referenceItemId: item1.id,
            position: "before",
          },
          { watchlistId: watchlist.id },
        ],
      },
    });

    expect(result.isError).not.toBe(true);
    expect(result.structuredContent).toMatchObject({
      results: [
        { index: 0, success: true, code: "reordered" },
        { index: 1, success: false, code: "invalid_reference" },
        { index: 2, success: false, code: "invalid_item" },
        { index: 3, success: false, code: "invalid_reorder" },
        {
          index: 4,
          success: false,
          code: "validation_error",
          message: "watchlistId, movedItemId, referenceItemId, and position are required.",
        },
      ],
    });
  });

  it("returns structured reorder failures for a missing and non-custom watchlist", async () => {
    const { watchlistItems, watchlists } = await import("@/db/Schema");
    const [releaseWatchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "MCP reorder release", itemOrderMode: "release" })
      .returning();
    const [item] = await mcp.database
      .getDb()
      .insert(watchlistItems)
      .values({
        watchlistId: releaseWatchlist.id,
        tmdbId: "release-item",
        title: "Release item",
        mediaType: "movie",
      })
      .returning();

    const nonCustom = await mcp.client.callTool({
      name: "reorder_watchlist_items",
      arguments: {
        reorders: [
          {
            watchlistId: releaseWatchlist.id,
            movedItemId: item.id,
            referenceItemId: 999_999,
            position: "before",
          },
        ],
      },
    });

    expect(nonCustom.isError).not.toBe(true);
    expect(nonCustom.structuredContent).toMatchObject({
      results: [{ index: 0, success: false, code: "not_custom_mode" }],
    });

    const missing = await mcp.client.callTool({
      name: "reorder_watchlist_items",
      arguments: {
        reorders: [{ watchlistId: 999_999, movedItemId: 1, referenceItemId: 2, position: "after" }],
      },
    });

    expect(missing.isError).not.toBe(true);
    expect(missing.structuredContent).toMatchObject({
      results: [{ index: 0, success: false, code: "not_found" }],
    });
  });

  it("sets a complete watchlist order atomically with token protection", async () => {
    const { watchlistItems, watchlists } = await import("@/db/Schema");
    const [watchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "MCP set order", itemOrderMode: "custom" })
      .returning();
    const [item1, item2, item3] = await mcp.database
      .getDb()
      .insert(watchlistItems)
      .values([
        {
          watchlistId: watchlist.id,
          tmdbId: "so1",
          title: "One",
          mediaType: "movie",
          customRank: 1,
        },
        {
          watchlistId: watchlist.id,
          tmdbId: "so2",
          title: "Two",
          mediaType: "movie",
          customRank: 2,
        },
        {
          watchlistId: watchlist.id,
          tmdbId: "so3",
          title: "Three",
          mediaType: "movie",
          customRank: 3,
        },
      ])
      .returning();

    const readResult = await mcp.client.callTool({
      name: "get_watchlist",
      arguments: { watchlistId: watchlist.id },
    });
    expect(readResult.isError).not.toBe(true);
    const readContent = readResult.structuredContent as { orderToken?: string };
    const orderToken = readContent.orderToken;
    expect(orderToken).toEqual(expect.stringMatching(/^sha256:/));

    const setResult = await mcp.client.callTool({
      name: "set_watchlist_order",
      arguments: {
        watchlistId: watchlist.id,
        orderedItemIds: [item3.id, item1.id, item2.id],
        expectedOrderToken: orderToken,
      },
    });
    expect(setResult.isError).not.toBe(true);
    expect(setResult.structuredContent).toMatchObject({
      success: true,
      code: "order_set",
      watchlistId: watchlist.id,
    });
    await expect(
      mcp.database
        .getDb()
        .select({ id: watchlistItems.id })
        .from(watchlistItems)
        .where(eq(watchlistItems.watchlistId, watchlist.id))
        .orderBy(watchlistItems.customRank),
    ).resolves.toEqual([{ id: item3.id }, { id: item1.id }, { id: item2.id }]);

    const staleResult = await mcp.client.callTool({
      name: "set_watchlist_order",
      arguments: {
        watchlistId: watchlist.id,
        orderedItemIds: [item1.id, item2.id, item3.id],
        expectedOrderToken: orderToken,
      },
    });
    expect(staleResult.isError).not.toBe(true);
    expect(staleResult.structuredContent).toMatchObject({
      success: false,
      code: "stale_order",
      watchlistId: watchlist.id,
    });
    const setContent = setResult.structuredContent as { orderToken?: string };
    expect((staleResult.structuredContent as { orderToken?: string }).orderToken).toEqual(
      setContent.orderToken,
    );
  });

  it("discovers distinct move item and parent tools with item-versus-parent semantics", async () => {
    const tools = await mcp.client.listTools();
    const moveItems = tools.tools.find((tool) => tool.name === "move_watchlist_items");
    const moveParents = tools.tools.find((tool) => tool.name === "move_watchlist_parents");

    expect(moveItems).toMatchObject({
      name: "move_watchlist_items",
      annotations: { readOnlyHint: false, destructiveHint: false },
    });
    expect(moveItems?.description).toContain("single item");
    expect(moveItems?.description).toContain("move_watchlist_parents");
    expect(moveItems?.inputSchema).toMatchObject({
      properties: { moves: { type: "array" } },
    });
    const moveItemsInput = moveItems?.inputSchema;
    const moveItemsProperties = (
      moveItemsInput as {
        properties?: { moves?: { items?: { properties?: Record<string, unknown> } } };
      }
    ).properties?.moves?.items?.properties;
    expect(moveItemsProperties).toMatchObject({
      watchlistItemId: { type: "integer" },
      destinationWatchlistId: { type: "integer" },
      position: { enum: ["beginning", "end", "before", "after"] },
    });
    expect(moveItemsProperties).not.toHaveProperty("parentId");
    expect(moveItems?.outputSchema).toMatchObject({
      properties: { results: { type: "array" } },
    });

    expect(moveParents).toMatchObject({
      name: "move_watchlist_parents",
      annotations: { readOnlyHint: false, destructiveHint: true },
    });
    expect(moveParents?.description).toContain("parent");
    expect(moveParents?.description).toContain("move_watchlist_items");
    expect(moveParents?.inputSchema).toMatchObject({
      properties: { moves: { type: "array" } },
    });
    const moveParentsInput = moveParents?.inputSchema;
    const moveParentsProperties = (
      moveParentsInput as {
        properties?: { moves?: { items?: { properties?: Record<string, unknown> } } };
      }
    ).properties?.moves?.items?.properties;
    expect(moveParentsProperties).toMatchObject({
      watchlistId: { type: "integer" },
      parentId: { type: "string" },
      destinationWatchlistId: { type: "integer" },
      position: { enum: ["beginning", "end", "before", "after"] },
    });
    expect(moveParentsProperties).not.toHaveProperty("watchlistItemId");
    expect(moveParents?.outputSchema).toMatchObject({
      properties: { results: { type: "array" } },
    });
  });

  it("moves a single watchlist item to a destination and persists the outcome", async () => {
    const { watchlistItems, watchlists } = await import("@/db/Schema");
    const [source, destination] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values([{ name: "MCP move source" }, { name: "MCP move destination" }])
      .returning();
    const [movedItem] = await mcp.database
      .getDb()
      .insert(watchlistItems)
      .values([
        {
          watchlistId: source.id,
          tmdbId: "move-target",
          source: "tmdb",
          mediaType: "movie",
          title: "Target",
        },
        {
          watchlistId: source.id,
          tmdbId: "move-sibling",
          source: "tmdb",
          mediaType: "movie",
          title: "Sibling",
        },
      ])
      .returning();

    const result = await mcp.client.callTool({
      name: "move_watchlist_items",
      arguments: {
        moves: [{ watchlistItemId: movedItem.id, destinationWatchlistId: destination.id }],
      },
    });

    expect(result.isError).not.toBe(true);
    expect(result.structuredContent).toMatchObject({
      results: [
        {
          index: 0,
          success: true,
          code: "moved",
          watchlistItemId: movedItem.id,
          destinationWatchlistId: destination.id,
          affectedCount: 1,
        },
      ],
    });

    const sourceItems = await mcp.database
      .getDb()
      .select({ id: watchlistItems.id, title: watchlistItems.title })
      .from(watchlistItems)
      .where(eq(watchlistItems.watchlistId, source.id));
    expect(sourceItems.map((row) => row.title)).toEqual(["Sibling"]);

    const destItems = await mcp.database
      .getDb()
      .select({ id: watchlistItems.id, title: watchlistItems.title })
      .from(watchlistItems)
      .where(eq(watchlistItems.watchlistId, destination.id));
    expect(destItems.map((row) => row.title)).toEqual(["Target"]);
  });

  it("preserves batch order across item moves and blocks duplicates without corrupting sources", async () => {
    const { watchlistItems, watchlists } = await import("@/db/Schema");
    const [source, destination] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values([{ name: "MCP item move partial" }, { name: "MCP item move partial dest" }])
      .returning();
    const [moveTarget, duplicateTarget] = await mcp.database
      .getDb()
      .insert(watchlistItems)
      .values([
        {
          watchlistId: source.id,
          tmdbId: "move-partial",
          source: "tmdb",
          mediaType: "movie",
          title: "Partial target",
        },
        {
          watchlistId: source.id,
          tmdbId: "move-duplicate",
          source: "tmdb",
          mediaType: "movie",
          title: "Duplicate target",
        },
      ])
      .returning();
    await mcp.database.getDb().insert(watchlistItems).values({
      watchlistId: destination.id,
      tmdbId: "move-duplicate",
      source: "tmdb",
      mediaType: "movie",
      title: "Existing duplicate",
    });

    const result = await mcp.client.callTool({
      name: "move_watchlist_items",
      arguments: {
        moves: [
          { watchlistItemId: moveTarget.id, destinationWatchlistId: destination.id },
          { watchlistItemId: duplicateTarget.id, destinationWatchlistId: destination.id },
          { watchlistItemId: 999_999, destinationWatchlistId: destination.id },
          { destinationWatchlistId: destination.id },
        ],
      },
    });

    expect(result.isError).not.toBe(true);
    expect(result.structuredContent).toMatchObject({
      results: [
        { index: 0, success: true, code: "moved", affectedCount: 1 },
        { index: 1, success: false, code: "duplicate" },
        { index: 2, success: false, code: "not_found" },
        {
          index: 3,
          success: false,
          code: "validation_error",
          message: "watchlistItemId and destinationWatchlistId are required.",
          affectedCount: 0,
        },
      ],
    });

    const sourceItems = await mcp.database
      .getDb()
      .select({ title: watchlistItems.title })
      .from(watchlistItems)
      .where(eq(watchlistItems.watchlistId, source.id));
    expect(sourceItems.map((row) => row.title)).toEqual(["Duplicate target"]);
  });

  it("moves an item into a custom-ordered watchlist only when a position is provided", async () => {
    const { watchlistItems, watchlists } = await import("@/db/Schema");
    const [source, destination] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values([
        { name: "MCP custom move source" },
        { name: "MCP custom move destination", itemOrderMode: "custom" },
      ])
      .returning();
    await mcp.database.getDb().insert(watchlistItems).values({
      watchlistId: destination.id,
      tmdbId: "move-existing",
      source: "tmdb",
      mediaType: "movie",
      title: "Existing",
      customRank: 1,
    });
    const [movedItem] = await mcp.database
      .getDb()
      .insert(watchlistItems)
      .values({
        watchlistId: source.id,
        tmdbId: "move-custom",
        source: "tmdb",
        mediaType: "movie",
        title: "Moved",
      })
      .returning();

    const missingPosition = await mcp.client.callTool({
      name: "move_watchlist_items",
      arguments: {
        moves: [{ watchlistItemId: movedItem.id, destinationWatchlistId: destination.id }],
      },
    });

    expect(missingPosition.isError).not.toBe(true);
    expect(missingPosition.structuredContent).toMatchObject({
      results: [{ index: 0, success: false, code: "insertion_choice_required" }],
    });

    const withPosition = await mcp.client.callTool({
      name: "move_watchlist_items",
      arguments: {
        moves: [
          {
            watchlistItemId: movedItem.id,
            destinationWatchlistId: destination.id,
            position: "beginning",
          },
        ],
      },
    });

    expect(withPosition.isError).not.toBe(true);
    expect(withPosition.structuredContent).toMatchObject({
      results: [{ index: 0, success: true, code: "moved" }],
    });

    await expect(
      mcp.database
        .getDb()
        .select({ title: watchlistItems.title })
        .from(watchlistItems)
        .where(eq(watchlistItems.watchlistId, destination.id))
        .orderBy(watchlistItems.customRank),
    ).resolves.toEqual([{ title: "Moved" }, { title: "Existing" }]);
  });

  it("moves a whole parent and its children as one operation and reports the affected count", async () => {
    const { watchlistItems, watchlists } = await import("@/db/Schema");
    const [source, destination] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values([{ name: "MCP parent move source" }, { name: "MCP parent move destination" }])
      .returning();
    const parentId = "tmdb:move-series";
    await mcp.database
      .getDb()
      .insert(watchlistItems)
      .values([
        {
          watchlistId: source.id,
          tmdbId: "episode-a",
          source: "tmdb",
          mediaType: "episode",
          title: "Pilot",
          parentId,
          parentTitle: "Move Series",
        },
        {
          watchlistId: source.id,
          tmdbId: "episode-b",
          source: "tmdb",
          mediaType: "episode",
          title: "Finale",
          parentId,
          parentTitle: "Move Series",
        },
        {
          watchlistId: source.id,
          tmdbId: "episode-c",
          source: "tmdb",
          mediaType: "episode",
          title: "Pilot",
          parentId: "tmdb:other-series",
          parentTitle: "Other Series",
        },
      ]);

    const result = await mcp.client.callTool({
      name: "move_watchlist_parents",
      arguments: {
        moves: [{ watchlistId: source.id, parentId, destinationWatchlistId: destination.id }],
      },
    });

    expect(result.isError).not.toBe(true);
    expect(result.structuredContent).toMatchObject({
      results: [
        {
          index: 0,
          success: true,
          code: "moved",
          watchlistId: source.id,
          parentId,
          destinationWatchlistId: destination.id,
          affectedCount: 2,
        },
      ],
    });

    const sourceItems = await mcp.database
      .getDb()
      .select({ parentId: watchlistItems.parentId, title: watchlistItems.title })
      .from(watchlistItems)
      .where(eq(watchlistItems.watchlistId, source.id));
    expect(sourceItems.map((row) => row.parentId)).toEqual(["tmdb:other-series"]);

    const destItems = await mcp.database
      .getDb()
      .select({ parentId: watchlistItems.parentId, title: watchlistItems.title })
      .from(watchlistItems)
      .where(eq(watchlistItems.watchlistId, destination.id));
    expect(destItems.map((row) => row.parentId)).toEqual([parentId, parentId]);
  });

  it("preserves batch order across parent moves and reports duplicate and not-found outcomes", async () => {
    const { watchlistItems, watchlists } = await import("@/db/Schema");
    const [source, destination] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values([{ name: "MCP parent move partial" }, { name: "MCP parent move partial dest" }])
      .returning();
    const parentId = "tmdb:partial-series";
    await mcp.database
      .getDb()
      .insert(watchlistItems)
      .values([
        {
          watchlistId: source.id,
          tmdbId: "episode-a",
          source: "tmdb",
          mediaType: "episode",
          title: "Pilot",
          parentId,
          parentTitle: "Partial Series",
        },
        {
          watchlistId: destination.id,
          tmdbId: "episode-a",
          source: "tmdb",
          mediaType: "episode",
          title: "Pilot",
          parentId,
          parentTitle: "Partial Series",
        },
      ]);

    const result = await mcp.client.callTool({
      name: "move_watchlist_parents",
      arguments: {
        moves: [
          { watchlistId: source.id, parentId, destinationWatchlistId: destination.id },
          { watchlistId: source.id, parentId, destinationWatchlistId: destination.id },
          {
            watchlistId: source.id,
            parentId: "tmdb:missing",
            destinationWatchlistId: destination.id,
          },
          { watchlistId: source.id },
        ],
      },
    });

    expect(result.isError).not.toBe(true);
    expect(result.structuredContent).toMatchObject({
      results: [
        { index: 0, success: false, code: "duplicate" },
        { index: 1, success: false, code: "duplicate" },
        { index: 2, success: false, code: "not_found" },
        {
          index: 3,
          success: false,
          code: "validation_error",
          message: "watchlistId, parentId, and destinationWatchlistId are required.",
          affectedCount: 0,
        },
      ],
    });

    const sourceItems = await mcp.database
      .getDb()
      .select({ parentId: watchlistItems.parentId })
      .from(watchlistItems)
      .where(eq(watchlistItems.watchlistId, source.id));
    expect(sourceItems.map((row) => row.parentId)).toEqual([parentId]);
  });

  it("moves a parent into a custom-ordered watchlist only when a position is provided", async () => {
    const { watchlistItems, watchlists } = await import("@/db/Schema");
    const [source, destination] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values([
        { name: "MCP custom parent move source" },
        { name: "MCP custom parent move destination", itemOrderMode: "custom" },
      ])
      .returning();
    const parentId = "tmdb:custom-series";
    await mcp.database.getDb().insert(watchlistItems).values({
      watchlistId: source.id,
      tmdbId: "episode-a",
      source: "tmdb",
      mediaType: "episode",
      title: "Pilot",
      parentId,
      parentTitle: "Custom Series",
    });

    const missingPosition = await mcp.client.callTool({
      name: "move_watchlist_parents",
      arguments: {
        moves: [{ watchlistId: source.id, parentId, destinationWatchlistId: destination.id }],
      },
    });

    expect(missingPosition.isError).not.toBe(true);
    expect(missingPosition.structuredContent).toMatchObject({
      results: [{ index: 0, success: false, code: "insertion_choice_required" }],
    });
  });

  it("moves an individual item without moving the whole parent group", async () => {
    const { watchlistItems, watchlists } = await import("@/db/Schema");
    const [source, destination] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values([{ name: "MCP item vs parent source" }, { name: "MCP item vs parent dest" }])
      .returning();
    const parentId = "tmdb:item-vs-parent";
    const [episode] = await mcp.database
      .getDb()
      .insert(watchlistItems)
      .values([
        {
          watchlistId: source.id,
          tmdbId: "episode-a",
          source: "tmdb",
          mediaType: "episode",
          title: "Pilot",
          parentId,
          parentTitle: "Series",
        },
        {
          watchlistId: source.id,
          tmdbId: "episode-b",
          source: "tmdb",
          mediaType: "episode",
          title: "Finale",
          parentId,
          parentTitle: "Series",
        },
      ])
      .returning();

    const result = await mcp.client.callTool({
      name: "move_watchlist_items",
      arguments: {
        moves: [{ watchlistItemId: episode.id, destinationWatchlistId: destination.id }],
      },
    });

    expect(result.isError).not.toBe(true);
    expect(result.structuredContent).toMatchObject({
      results: [{ index: 0, success: true, code: "moved", affectedCount: 1 }],
    });

    const sourceItems = await mcp.database
      .getDb()
      .select({ title: watchlistItems.title })
      .from(watchlistItems)
      .where(eq(watchlistItems.watchlistId, source.id));
    expect(sourceItems.map((row) => row.title)).toEqual(["Finale"]);
  });

  describe("anchored insert and move contract", () => {
    it("accepts referenceItemId and before/after on the four anchor-capable tools", async () => {
      const tools = await mcp.client.listTools();
      const anchorPositions = ["before", "after"];

      for (const toolName of [
        "add_media_to_watchlists",
        "add_custom_items_to_watchlists",
        "move_watchlist_items",
        "move_watchlist_parents",
      ]) {
        const tool = tools.tools.find((entry) => entry.name === toolName);
        expect(tool, `${toolName} should be registered`).toBeDefined();
        const schema = tool?.inputSchema as {
          properties?: Record<string, { enum?: string[]; type?: string }>;
        };
        const additionSchema = schema?.properties?.additions;
        const itemSchema = schema?.properties?.items;
        const moveSchema = schema?.properties?.moves;
        const additionProps =
          (additionSchema as { items?: { properties?: Record<string, unknown> } } | undefined)
            ?.items?.properties ??
          (itemSchema as { items?: { properties?: Record<string, unknown> } } | undefined)?.items
            ?.properties ??
          (moveSchema as { items?: { properties?: Record<string, unknown> } } | undefined)?.items
            ?.properties;
        expect(additionProps).toBeDefined();
        const positionProp =
          (additionProps as Record<string, { enum?: string[] }>).insertionPosition ??
          (additionProps as Record<string, { enum?: string[] }>).position;
        expect(positionProp?.enum).toEqual(expect.arrayContaining(anchorPositions));
        expect((additionProps as Record<string, { type?: string }>).referenceItemId?.type).toBe(
          "integer",
        );
      }
    });

    it("inserts a TMDB movie before an existing reference when called via MCP", async () => {
      const { watchlistItems, watchlists } = await import("@/db/Schema");
      process.env.TMDB_API_KEY = "test-tmdb-key";
      const [watchlist] = await mcp.database
        .getDb()
        .insert(watchlists)
        .values({ name: "MCP anchor add", itemOrderMode: "custom" })
        .returning();
      const [reference] = await mcp.database
        .getDb()
        .insert(watchlistItems)
        .values({
          watchlistId: watchlist.id,
          tmdbId: "anchor-existing",
          source: "tmdb",
          mediaType: "movie",
          title: "Existing Anchor",
          customRank: 1,
        })
        .returning();
      const fetchMock = vi.spyOn(globalThis, "fetch").mockResolvedValueOnce(
        new Response(
          JSON.stringify({
            title: "Inserted Before Existing",
            poster_path: null,
            release_date: "2024-04-01",
            vote_average: 7.4,
            runtime: 100,
          }),
          { status: 200, headers: { "Content-Type": "application/json" } },
        ),
      );

      const result = await mcp.client.callTool({
        name: "add_media_to_watchlists",
        arguments: {
          additions: [
            {
              watchlistId: watchlist.id,
              provider: "tmdb",
              providerId: "700",
              mediaType: "movie",
              insertionPosition: "before",
              referenceItemId: reference!.id,
            },
          ],
        },
      });

      expect(result.isError).not.toBe(true);
      expect(result.structuredContent).toMatchObject({
        results: [
          { index: 0, success: true, code: "added", watchlistId: watchlist.id, affectedCount: 1 },
        ],
      });

      const items = await mcp.database
        .getDb()
        .select({ title: watchlistItems.title, customRank: watchlistItems.customRank })
        .from(watchlistItems)
        .where(eq(watchlistItems.watchlistId, watchlist.id))
        .orderBy(watchlistItems.customRank);
      expect(items.map((row) => row.title)).toEqual([
        "Inserted Before Existing",
        "Existing Anchor",
      ]);
      expect(items.map((row) => row.customRank)).toEqual([1, 2]);
      fetchMock.mockRestore();
    });

    it("rejects an anchored MCP add on a release-ordered list with not_custom_mode", async () => {
      const { watchlists } = await import("@/db/Schema");
      const [watchlist] = await mcp.database
        .getDb()
        .insert(watchlists)
        .values({ name: "MCP release anchor block", itemOrderMode: "release" })
        .returning();

      const result = await mcp.client.callTool({
        name: "add_media_to_watchlists",
        arguments: {
          additions: [
            {
              watchlistId: watchlist.id,
              provider: "tmdb",
              providerId: "701",
              mediaType: "movie",
              insertionPosition: "before",
              referenceItemId: 999_999,
            },
          ],
        },
      });

      expect(result.isError).not.toBe(true);
      expect(result.structuredContent).toMatchObject({
        results: [
          {
            index: 0,
            success: false,
            code: "not_custom_mode",
            affectedCount: 0,
          },
        ],
      });
    });

    it("rejects an anchored MCP add whose reference item is unknown with invalid_reference", async () => {
      const { watchlists } = await import("@/db/Schema");
      const [watchlist] = await mcp.database
        .getDb()
        .insert(watchlists)
        .values({ name: "MCP missing anchor reference", itemOrderMode: "custom" })
        .returning();

      const result = await mcp.client.callTool({
        name: "add_custom_items_to_watchlists",
        arguments: {
          items: [
            {
              watchlistId: watchlist.id,
              title: "Anchored pick",
              mediaType: "movie",
              year: "2025",
              insertionPosition: "before",
              referenceItemId: 424_242,
            },
          ],
        },
      });

      expect(result.isError).not.toBe(true);
      expect(result.structuredContent).toMatchObject({
        results: [{ index: 0, success: false, code: "invalid_reference" }],
      });
    });

    it("moves a watchlist item before an existing reference when called via MCP", async () => {
      const { watchlistItems, watchlists } = await import("@/db/Schema");
      const [source, destination] = await mcp.database
        .getDb()
        .insert(watchlists)
        .values([
          { name: "MCP anchor move source" },
          { name: "MCP anchor move dest", itemOrderMode: "custom" },
        ])
        .returning();
      const [reference] = await mcp.database
        .getDb()
        .insert(watchlistItems)
        .values([
          {
            watchlistId: destination.id,
            tmdbId: "anchor-move-existing-1",
            source: "tmdb",
            mediaType: "movie",
            title: "Anchor",
            customRank: 1,
          },
          {
            watchlistId: destination.id,
            tmdbId: "anchor-move-existing-2",
            source: "tmdb",
            mediaType: "movie",
            title: "Tail",
            customRank: 2,
          },
        ])
        .returning();
      const [movedItem] = await mcp.database
        .getDb()
        .insert(watchlistItems)
        .values({
          watchlistId: source.id,
          tmdbId: "anchor-move-item",
          source: "tmdb",
          mediaType: "movie",
          title: "Moved Before Anchor",
        })
        .returning();

      const result = await mcp.client.callTool({
        name: "move_watchlist_items",
        arguments: {
          moves: [
            {
              watchlistItemId: movedItem!.id,
              destinationWatchlistId: destination.id,
              position: "before",
              referenceItemId: reference!.id,
            },
          ],
        },
      });

      expect(result.isError).not.toBe(true);
      expect(result.structuredContent).toMatchObject({
        results: [{ index: 0, success: true, code: "moved", affectedCount: 1 }],
      });

      const titles = await mcp.database
        .getDb()
        .select({ title: watchlistItems.title })
        .from(watchlistItems)
        .where(eq(watchlistItems.watchlistId, destination.id))
        .orderBy(watchlistItems.customRank);
      expect(titles.map((row) => row.title)).toEqual(["Moved Before Anchor", "Anchor", "Tail"]);
    });

    it("moves a parent group so the first sibling lands at the anchor and the rest trail", async () => {
      const { watchlistItems, watchlists } = await import("@/db/Schema");
      const [source, destination] = await mcp.database
        .getDb()
        .insert(watchlists)
        .values([
          { name: "MCP anchor parent source" },
          { name: "MCP anchor parent dest", itemOrderMode: "custom" },
        ])
        .returning();
      const [reference] = await mcp.database
        .getDb()
        .insert(watchlistItems)
        .values([
          {
            watchlistId: destination.id,
            tmdbId: "anchor-parent-dest-1",
            source: "tmdb",
            mediaType: "movie",
            title: "Head",
            customRank: 1,
          },
          {
            watchlistId: destination.id,
            tmdbId: "anchor-parent-dest-2",
            source: "tmdb",
            mediaType: "movie",
            title: "Tail",
            customRank: 2,
          },
        ])
        .returning();
      const parentId = "tmdb:anchor-parent-source";
      await mcp.database
        .getDb()
        .insert(watchlistItems)
        .values([
          {
            watchlistId: source.id,
            tmdbId: "anchor-parent-source-1",
            source: "tmdb",
            mediaType: "episode",
            title: "Parent",
            parentId,
            parentTitle: "Series",
          },
          {
            watchlistId: source.id,
            tmdbId: "anchor-parent-source-2",
            source: "tmdb",
            mediaType: "episode",
            title: "Pilot",
            parentId,
            parentTitle: "Series",
          },
        ]);

      const result = await mcp.client.callTool({
        name: "move_watchlist_parents",
        arguments: {
          moves: [
            {
              watchlistId: source.id,
              parentId,
              destinationWatchlistId: destination.id,
              position: "after",
              referenceItemId: reference!.id,
            },
          ],
        },
      });

      expect(result.isError).not.toBe(true);
      expect(result.structuredContent).toMatchObject({
        results: [{ index: 0, success: true, code: "moved", affectedCount: 2 }],
      });

      const titles = await mcp.database
        .getDb()
        .select({ title: watchlistItems.title })
        .from(watchlistItems)
        .where(eq(watchlistItems.watchlistId, destination.id))
        .orderBy(watchlistItems.customRank);
      expect(titles.map((row) => row.title)).toEqual(["Head", "Parent", "Pilot", "Tail"]);
    });
  });
});
