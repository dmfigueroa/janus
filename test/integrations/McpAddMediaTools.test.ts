import { asc, eq } from "drizzle-orm";
import { describe, expect, it, vi } from "vitest";
import { z } from "zod";
import { captureServerLogs } from "@test/support/LogCapture";
import { installMcpHarness } from "@test/support/McpHarness";

function readFetchUrl(input: Request | string | URL) {
  return input instanceof Request ? input.url : input.toString();
}

describe("MCP add media tools", () => {
  const mcp = installMcpHarness();

  it("preserves custom addition neighbors when a failed operation has an unknown affected count", async () => {
    const addition = await import("@/features/watchlists/add/AddCustomItem.server");
    const operation = vi
      .spyOn(addition, "addCustomItemToWatchlist")
      .mockResolvedValueOnce({ success: true, code: "added", message: "Added", affectedCount: 1 })
      .mockRejectedValueOnce(new Error("private failure"))
      .mockResolvedValueOnce({ success: true, code: "added", message: "Added", affectedCount: 1 });
    captureServerLogs();
    try {
      const result = await mcp.client.callTool({
        name: "add_custom_items_to_watchlists",
        arguments: {
          items: ["First", "Unknown", "Last"].map((title) => ({
            watchlistId: 1,
            title,
            mediaType: "movie",
          })),
        },
      });
      expect(result.isError).not.toBe(true);
      expect(result.structuredContent).toMatchObject({
        results: [
          { index: 0, success: true, affectedCount: 1 },
          { index: 1, success: false, code: "internal_error" },
          { index: 2, success: true, affectedCount: 1 },
        ],
      });
      const content = z
        .object({ results: z.array(z.record(z.unknown())) })
        .parse(result.structuredContent);
      expect(content.results[1]).not.toHaveProperty("affectedCount");
      expect(JSON.stringify(result)).not.toContain("private failure");
      expect(operation).toHaveBeenCalledTimes(3);
    } finally {
      operation.mockRestore();
    }
  });

  it("adds a TMDB movie from its provider ID using canonical metadata", async () => {
    process.env.TMDB_API_KEY = "test-tmdb-key";
    const { watchlistItems, watchlists } = await import("@/db/Schema");
    const [watchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "MCP movie additions" })
      .returning();
    const fetchMock = vi.spyOn(globalThis, "fetch").mockResolvedValueOnce(
      new Response(
        JSON.stringify({
          title: "Canonical Movie Title",
          poster_path: "/canonical-poster.jpg",
          release_date: "2024-02-03",
          vote_average: 8.7,
          runtime: 127,
        }),
        { status: 200, headers: { "Content-Type": "application/json" } },
      ),
    );

    const tools = await mcp.client.listTools();
    const addMedia = tools.tools.find((tool) => tool.name === "add_media_to_watchlists");

    expect(addMedia).toMatchObject({
      name: "add_media_to_watchlists",
      annotations: { readOnlyHint: false, destructiveHint: false },
    });
    expect(addMedia?.description).toContain("TV additions expand into episodes");
    expect(addMedia?.inputSchema).toMatchObject({
      properties: { additions: { type: "array" } },
    });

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
        ],
      },
    });

    expect(result.isError).not.toBe(true);
    expect(result.structuredContent).toMatchObject({
      results: [
        {
          index: 0,
          success: true,
          code: "added",
          watchlistId: watchlist.id,
          provider: "tmdb",
          providerId: "550",
          affectedCount: 1,
        },
      ],
    });
    const [item] = await mcp.database
      .getDb()
      .select()
      .from(watchlistItems)
      .where(eq(watchlistItems.watchlistId, watchlist.id));
    expect(item).toMatchObject({
      tmdbId: "550",
      title: "Canonical Movie Title",
      releaseDate: "2024-02-03",
      posterPath: "/canonical-poster.jpg",
    });
    fetchMock.mockRestore();
  });

  it("adds supported provider media canonically and preserves mixed-batch outcomes", async () => {
    process.env.RAWG_API_KEY = "test-rawg-key";
    process.env.GOOGLE_BOOKS_API_KEY = "test-google-books-key";
    process.env.COMICVINE_API_KEY = "test-comicvine-key";
    const { watchlistItems, watchlists } = await import("@/db/Schema");
    const [watchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "MCP canonical providers" })
      .returning();
    const fetchMock = vi.spyOn(globalThis, "fetch").mockImplementation(async (input) => {
      const url = readFetchUrl(input);
      if (url.includes("rawg.io")) {
        return new Response(
          JSON.stringify({ id: 3498, name: "Canonical Game", released: "2013-09-17" }),
          { status: 200, headers: { "Content-Type": "application/json" } },
        );
      }
      if (url.includes("googleapis.com")) {
        return new Response(
          JSON.stringify({
            id: "book-42",
            volumeInfo: { title: "Canonical Book", publishedDate: "1969-03-01" },
          }),
          { status: 200, headers: { "Content-Type": "application/json" } },
        );
      }
      if (url.includes("/volume/")) {
        return new Response(
          JSON.stringify({ error: "OK", results: { id: 4050, name: "Canonical Volume" } }),
          { status: 200, headers: { "Content-Type": "application/json" } },
        );
      }
      return new Response(
        JSON.stringify({
          error: "OK",
          number_of_total_results: 1,
          results: [{ id: 1, name: "Canonical Issue", issue_number: "1" }],
        }),
        { status: 200, headers: { "Content-Type": "application/json" } },
      );
    });

    const result = await mcp.client.callTool({
      name: "add_media_to_watchlists",
      arguments: {
        additions: [
          {
            watchlistId: watchlist.id,
            provider: "google_books",
            providerId: "book-42",
            mediaType: "book",
          },
          { watchlistId: watchlist.id, provider: "rawg", providerId: "3498", mediaType: "game" },
          {
            watchlistId: watchlist.id,
            provider: "comicvine",
            providerId: "4050",
            mediaType: "comic",
          },
          { watchlistId: watchlist.id, provider: "anilist", providerId: "1", mediaType: "anime" },
        ],
      },
    });

    expect(result.structuredContent).toMatchObject({
      results: [
        { index: 0, success: true, code: "added", provider: "google_books" },
        { index: 1, success: true, code: "added", provider: "rawg" },
        { index: 2, success: true, code: "added", provider: "comicvine", affectedCount: 1 },
        { index: 3, success: false, code: "unsupported", provider: "anilist" },
      ],
    });
    await expect(
      mcp.database
        .getDb()
        .select({
          source: watchlistItems.source,
          title: watchlistItems.title,
          parentTitle: watchlistItems.parentTitle,
        })
        .from(watchlistItems)
        .where(eq(watchlistItems.watchlistId, watchlist.id)),
    ).resolves.toEqual(
      expect.arrayContaining([
        expect.objectContaining({ source: "google_books", title: "Canonical Book" }),
        expect.objectContaining({ source: "rawg", title: "Canonical Game" }),
        expect.objectContaining({ source: "comicvine", parentTitle: "Canonical Volume" }),
      ]),
    );
    fetchMock.mockRestore();
  });

  it("expands TMDB TV additions and reports no new episodes on a repeat request", async () => {
    process.env.TMDB_API_KEY = "test-tmdb-key";
    const { watchlists } = await import("@/db/Schema");
    const [watchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "MCP TV additions" })
      .returning();
    const fetchMock = vi
      .spyOn(globalThis, "fetch")
      .mockResolvedValueOnce(
        new Response(
          JSON.stringify({
            name: "Canonical Show",
            poster_path: "/show-poster.jpg",
            seasons: [{ season_number: 0 }, { season_number: 1 }],
          }),
          { status: 200, headers: { "Content-Type": "application/json" } },
        ),
      )
      .mockResolvedValueOnce(
        new Response(
          JSON.stringify({
            episodes: [
              {
                id: 101,
                name: "Pilot",
                season_number: 1,
                episode_number: 1,
                still_path: null,
                air_date: "2024-01-10",
                vote_average: 7.2,
                runtime: 42,
              },
              {
                id: 102,
                name: "Second Wave",
                season_number: 1,
                episode_number: 2,
                still_path: null,
                air_date: "2024-01-17",
                vote_average: 7.8,
                runtime: 44,
              },
            ],
          }),
          { status: 200, headers: { "Content-Type": "application/json" } },
        ),
      )
      .mockResolvedValueOnce(
        new Response(
          JSON.stringify({
            name: "Canonical Show",
            poster_path: "/show-poster.jpg",
            seasons: [{ season_number: 1 }],
          }),
          { status: 200, headers: { "Content-Type": "application/json" } },
        ),
      )
      .mockResolvedValueOnce(
        new Response(
          JSON.stringify({
            episodes: [
              {
                id: 101,
                name: "Pilot",
                season_number: 1,
                episode_number: 1,
                still_path: null,
                air_date: "2024-01-10",
                vote_average: 7.2,
                runtime: 42,
              },
              {
                id: 102,
                name: "Second Wave",
                season_number: 1,
                episode_number: 2,
                still_path: null,
                air_date: "2024-01-17",
                vote_average: 7.8,
                runtime: 44,
              },
            ],
          }),
          { status: 200, headers: { "Content-Type": "application/json" } },
        ),
      );
    const arguments_ = {
      additions: [
        { watchlistId: watchlist.id, provider: "tmdb", providerId: "1399", mediaType: "tv" },
      ],
    };

    const firstResult = await mcp.client.callTool({
      name: "add_media_to_watchlists",
      arguments: arguments_,
    });
    const repeatedResult = await mcp.client.callTool({
      name: "add_media_to_watchlists",
      arguments: arguments_,
    });

    expect(firstResult.structuredContent).toMatchObject({
      results: [{ success: true, code: "added", affectedCount: 2 }],
    });
    expect(repeatedResult.structuredContent).toMatchObject({
      results: [{ success: true, code: "no_new_items", affectedCount: 0 }],
    });
    fetchMock.mockRestore();
  });

  it("adds selected ComicVine issues in input order to a custom-ordered watchlist", async () => {
    process.env.COMICVINE_API_KEY = "test-comicvine-key";
    const { watchlistItems, watchlists } = await import("@/db/Schema");
    const [watchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "MCP selected issues", itemOrderMode: "custom" })
      .returning();
    const fetchMock = vi.spyOn(globalThis, "fetch").mockImplementation(async (input) => {
      const issueId = readFetchUrl(input).match(/issue\/4000-(\d+)/)?.[1];
      if (issueId === "9001") {
        await new Promise((resolve) => setTimeout(resolve, 20));
      }

      return new Response(
        JSON.stringify({
          error: "OK",
          results: {
            id: Number(issueId),
            name: issueId === "9001" ? "First Selected Issue" : "Second Selected Issue",
            issue_number: issueId === "9001" ? "1" : "2",
            volume: { id: 4050, name: "Canonical Volume" },
          },
        }),
        { status: 200, headers: { "Content-Type": "application/json" } },
      );
    });

    const result = await mcp.client.callTool({
      name: "add_media_to_watchlists",
      arguments: {
        additions: [
          {
            watchlistId: watchlist.id,
            provider: "comicvine",
            providerId: "9001",
            mediaType: "comic_issue",
            parent: { title: "Agent supplied context" },
            insertionPosition: "end",
          },
          {
            watchlistId: watchlist.id,
            provider: "comicvine",
            providerId: "9002",
            mediaType: "comic_issue",
            insertionPosition: "end",
          },
          {
            watchlistId: watchlist.id,
            provider: "comicvine",
            providerId: "9001",
            mediaType: "comic_issue",
            insertionPosition: "end",
          },
        ],
      },
    });

    expect(result.structuredContent).toMatchObject({
      results: [
        { index: 0, success: true, code: "added", affectedCount: 1 },
        { index: 1, success: true, code: "added", affectedCount: 1 },
        { index: 2, success: true, code: "duplicate", affectedCount: 0 },
      ],
    });
    await expect(
      mcp.database
        .getDb()
        .select({ title: watchlistItems.title })
        .from(watchlistItems)
        .where(eq(watchlistItems.watchlistId, watchlist.id))
        .orderBy(asc(watchlistItems.customRank)),
    ).resolves.toEqual([{ title: "First Selected Issue" }, { title: "Second Selected Issue" }]);
    fetchMock.mockRestore();
  });

  it("adds a single ComicVine issue when a read result is fed back with its parent volume", async () => {
    process.env.COMICVINE_API_KEY = "test-comicvine-key";
    const { watchlistItems, watchlists } = await import("@/db/Schema");
    const [watchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "MCP comic read back" })
      .returning();
    await mcp.database.getDb().insert(watchlistItems).values({
      watchlistId: watchlist.id,
      tmdbId: "9001",
      source: "comicvine",
      mediaType: "comic",
      title: "Read Back Issue",
      parentId: "comicvine:4050",
      parentTitle: "Canonical Volume",
      episode: "7",
    });
    const fetchMock = vi.spyOn(globalThis, "fetch").mockImplementation(async (input) => {
      const url = readFetchUrl(input);
      if (url.includes("/volume/")) {
        throw new Error("Volume endpoint should not be reached for a parented comic addition");
      }
      const issueId = url.match(/issue\/4000-(\d+)/)?.[1];
      return new Response(
        JSON.stringify({
          error: "OK",
          results: {
            id: Number(issueId),
            name: "Read Back Issue",
            issue_number: "7",
            volume: { id: 4050, name: "Canonical Volume" },
          },
        }),
        { status: 200, headers: { "Content-Type": "application/json" } },
      );
    });

    const readResult = await mcp.client.callTool({
      name: "get_watchlist",
      arguments: { watchlistId: watchlist.id },
    });
    const item = (readResult.structuredContent as { items: Record<string, unknown>[] }).items[0];

    const addResult = await mcp.client.callTool({
      name: "add_media_to_watchlists",
      arguments: {
        additions: [
          {
            watchlistId: watchlist.id,
            provider: item.provider,
            providerId: item.providerId,
            mediaType: item.mediaType,
            parent: item.parent,
          },
        ],
      },
    });

    expect(addResult.structuredContent).toMatchObject({
      results: [{ success: true, code: "duplicate", affectedCount: 0 }],
    });
    fetchMock.mockRestore();
  });

  it("adds a selected TMDB episode using its required parent show ID", async () => {
    process.env.TMDB_API_KEY = "test-tmdb-key";
    const { watchlistItems, watchlists } = await import("@/db/Schema");
    const [watchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "MCP selected episode" })
      .returning();
    const fetchMock = vi.spyOn(globalThis, "fetch").mockImplementation(async (input) => {
      const url = readFetchUrl(input);
      if (url.includes("/season/1")) {
        return new Response(
          JSON.stringify({
            episodes: [
              {
                id: 1002,
                name: "Canonical Episode",
                season_number: 1,
                episode_number: 2,
                still_path: null,
                air_date: "2024-01-17",
                vote_average: 7.8,
                runtime: 44,
              },
            ],
          }),
          { status: 200, headers: { "Content-Type": "application/json" } },
        );
      }
      return new Response(
        JSON.stringify({
          name: "Canonical Show",
          poster_path: "/show.jpg",
          seasons: [{ season_number: 1 }],
        }),
        { status: 200, headers: { "Content-Type": "application/json" } },
      );
    });

    const result = await mcp.client.callTool({
      name: "add_media_to_watchlists",
      arguments: {
        additions: [
          {
            watchlistId: watchlist.id,
            provider: "tmdb",
            providerId: "1002",
            mediaType: "episode",
            parent: { providerId: "1399", title: "Agent supplied title" },
          },
        ],
      },
    });

    expect(result.structuredContent).toMatchObject({
      results: [{ success: true, code: "added", affectedCount: 1 }],
    });
    const [item] = await mcp.database
      .getDb()
      .select()
      .from(watchlistItems)
      .where(eq(watchlistItems.watchlistId, watchlist.id));
    expect(item).toMatchObject({
      tmdbId: "1002",
      mediaType: "episode",
      title: "Canonical Episode",
      parentId: "tmdb:1399",
      parentTitle: "Canonical Show",
    });
    fetchMock.mockRestore();
  });

  it("rejects invalid TMDB episode parent show IDs", async () => {
    const { watchlists } = await import("@/db/Schema");
    const [watchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "MCP malformed episode parent" })
      .returning();

    const result = await mcp.client.callTool({
      name: "add_media_to_watchlists",
      arguments: {
        additions: [
          {
            watchlistId: watchlist.id,
            provider: "tmdb",
            providerId: "1002",
            mediaType: "episode",
            parent: { providerId: "1399junk" },
          },
          {
            watchlistId: watchlist.id,
            provider: "tmdb",
            providerId: "1002",
            mediaType: "episode",
            parent: { providerId: "0" },
          },
          {
            watchlistId: watchlist.id,
            provider: "tmdb",
            providerId: "1002",
            mediaType: "episode",
            parent: { providerId: "9007199254740992" },
          },
        ],
      },
    });

    expect(result.structuredContent).toMatchObject({
      results: [
        {
          success: false,
          code: "validation_error",
          message: "Parent provider ID must be a TMDB numeric ID.",
          affectedCount: 0,
        },
        {
          success: false,
          code: "validation_error",
          message: "Parent provider ID must be a positive safe integer.",
          affectedCount: 0,
        },
        {
          success: false,
          code: "validation_error",
          message: "Parent provider ID must be a positive safe integer.",
          affectedCount: 0,
        },
      ],
    });
  });

  it("preserves batch order when a missing destination fails beside a valid addition", async () => {
    process.env.TMDB_API_KEY = "test-tmdb-key";
    const { watchlists } = await import("@/db/Schema");
    const [watchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "MCP partial additions" })
      .returning();
    const fetchMock = vi.spyOn(globalThis, "fetch").mockResolvedValueOnce(
      new Response(
        JSON.stringify({
          title: "Partial Success",
          poster_path: null,
          release_date: "2024-02-03",
          vote_average: 8.7,
          runtime: 127,
        }),
        { status: 200, headers: { "Content-Type": "application/json" } },
      ),
    );

    const result = await mcp.client.callTool({
      name: "add_media_to_watchlists",
      arguments: {
        additions: [
          { watchlistId: watchlist.id, provider: "tmdb", providerId: "551", mediaType: "movie" },
          { watchlistId: 999_999, provider: "tmdb", providerId: "552", mediaType: "movie" },
        ],
      },
    });

    expect(result.structuredContent).toMatchObject({
      results: [
        { index: 0, success: true, code: "added", affectedCount: 1 },
        {
          index: 1,
          success: false,
          code: "not_found",
          message: "Watchlist not found.",
          affectedCount: 0,
        },
      ],
    });
    fetchMock.mockRestore();
  });

  it("returns per-addition provider failures without discarding successful batch additions", async () => {
    process.env.TMDB_API_KEY = "test-tmdb-key";
    const { watchlists } = await import("@/db/Schema");
    const [watchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "MCP provider failure isolation" })
      .returning();
    const fetchMock = vi.spyOn(globalThis, "fetch").mockImplementation(async (input) => {
      const url = readFetchUrl(input);
      if (url.includes("/movie/554")) {
        return new Response(
          JSON.stringify({
            title: "Successful Movie",
            poster_path: null,
            release_date: "2024-02-03",
            vote_average: 8.7,
            runtime: 127,
          }),
          { status: 200, headers: { "Content-Type": "application/json" } },
        );
      }
      if (url.includes("/tv/1399/season/1")) {
        return new Response(JSON.stringify({ status_code: 503, status_message: "Unavailable" }), {
          status: 503,
          headers: { "Content-Type": "application/json" },
        });
      }
      return new Response(
        JSON.stringify({
          name: "Unavailable Show",
          poster_path: null,
          seasons: [{ season_number: 1 }],
        }),
        { status: 200, headers: { "Content-Type": "application/json" } },
      );
    });

    const result = await mcp.client.callTool({
      name: "add_media_to_watchlists",
      arguments: {
        additions: [
          { watchlistId: watchlist.id, provider: "tmdb", providerId: "1399", mediaType: "tv" },
          {
            watchlistId: watchlist.id,
            provider: "tmdb",
            providerId: "554",
            mediaType: "movie",
          },
        ],
      },
    });

    expect(result.isError).not.toBe(true);
    expect(result.structuredContent).toMatchObject({
      results: [
        { index: 0, success: false, code: "provider_unavailable", affectedCount: 0 },
        { index: 1, success: true, code: "added", affectedCount: 1 },
      ],
    });
    fetchMock.mockRestore();
  });

  it("isolates unexpected addition defects and continues the batch in order", async () => {
    const { watchlists, watchlistItems } = await import("@/db/Schema");
    const [watchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "Independent addition failures" })
      .returning();
    vi.stubEnv("TMDB_API_KEY", "test-key");
    const fetchMock = vi.spyOn(globalThis, "fetch").mockImplementation(async (input) => {
      const id = readFetchUrl(input).split("/").at(-1);
      return Response.json({
        title: id === "701" ? "Fail this addition" : "Keep this addition",
        poster_path: null,
      });
    });
    const logs = captureServerLogs();
    mcp.database
      .getDb()
      .$client.exec(
        "CREATE TEMP TRIGGER fail_one_addition BEFORE INSERT ON watchlist_items WHEN NEW.title = 'Fail this addition' BEGIN SELECT RAISE(ABORT, 'forced defect'); END",
      );
    try {
      const result = await mcp.client.callTool({
        name: "add_media_to_watchlists",
        arguments: {
          additions: ["700", "701", "702"].map((providerId) => ({
            watchlistId: watchlist.id,
            provider: "tmdb",
            providerId,
            mediaType: "movie",
          })),
        },
      });
      expect(result.isError).not.toBe(true);
      expect(result.structuredContent).toMatchObject({
        results: [
          { index: 0, success: true, code: "added", affectedCount: 1 },
          { index: 1, success: false, code: "internal_error", affectedCount: 0 },
          { index: 2, success: true, code: "added", affectedCount: 1 },
        ],
      });
      const items = await mcp.database
        .getDb()
        .select()
        .from(watchlistItems)
        .where(eq(watchlistItems.watchlistId, watchlist.id));
      expect(items.map((item) => item.tmdbId)).toEqual(["700", "702"]);
      expect(logs).toContainEqual(
        expect.objectContaining({
          requestId: "mcp-test-request",
          event: "mcp.batch.operation_failed",
          tool: "add_media_to_watchlists",
          operation: "add_media",
          index: 1,
          watchlistId: watchlist.id,
          provider: "tmdb",
          outcome: "internal_error",
          durationMs: expect.any(Number),
        }),
      );
    } finally {
      mcp.database.getDb().$client.exec("DROP TRIGGER fail_one_addition");
      fetchMock.mockRestore();
      vi.unstubAllEnvs();
    }
  });

  it.each([
    { provider: "tmdb", mediaType: "movie", configuration: "TMDB_API_KEY" },
    { provider: "google_books", mediaType: "book", configuration: "GOOGLE_BOOKS_API_KEY" },
    { provider: "rawg", mediaType: "game", configuration: "RAWG_API_KEY" },
    { provider: "comicvine", mediaType: "comic", configuration: "COMICVINE_API_KEY" },
  ])(
    "distinguishes missing $provider configuration from an outage",
    async ({ provider, mediaType, configuration }) => {
      vi.stubEnv(configuration, "");
      try {
        const result = await mcp.client.callTool({
          name: "add_media_to_watchlists",
          arguments: { additions: [{ watchlistId: 1, provider, mediaType, providerId: "891234" }] },
        });
        expect(result.structuredContent).toMatchObject({
          results: [{ success: false, code: "provider_not_configured", affectedCount: 0 }],
        });
      } finally {
        vi.unstubAllEnvs();
      }
    },
  );

  it.each([
    { provider: "tmdb", mediaType: "movie", configuration: "TMDB_API_KEY" },
    { provider: "google_books", mediaType: "book", configuration: "GOOGLE_BOOKS_API_KEY" },
    { provider: "rawg", mediaType: "game", configuration: "RAWG_API_KEY" },
    { provider: "comicvine", mediaType: "comic_issue", configuration: "COMICVINE_API_KEY" },
  ])(
    "classifies $provider request and response failures without parsing messages",
    async ({ provider, mediaType, configuration }) => {
      vi.stubEnv(configuration, "test-key");
      const fetchMock = vi.spyOn(globalThis, "fetch");
      try {
        const failureCases = ["http", "network", "json", "schema"];
        for (const failure of failureCases) {
          fetchMock.mockImplementation(async () => {
            if (failure === "network") throw new TypeError("Transport unavailable");
            if (failure === "http") return new Response("Provider failure", { status: 503 });
            if (failure === "json") return new Response("Invalid JSON", { status: 200 });
            return Response.json({ invalid: "provider response" });
          });
          const result = await mcp.client.callTool({
            name: "add_media_to_watchlists",
            arguments: {
              additions: [{ watchlistId: 1, provider, mediaType, providerId: "891235" }],
            },
          });
          expect(result.structuredContent).toMatchObject({
            results: [{ success: false, code: "provider_unavailable", affectedCount: 0 }],
          });
        }
      } finally {
        fetchMock.mockRestore();
        vi.unstubAllEnvs();
      }
    },
  );

  it.each(["tv", "episode"])(
    "rejects malformed TMDB season responses before adding %s items",
    async (mediaType) => {
      const { watchlists, watchlistItems } = await import("@/db/Schema");
      const [watchlist] = await mcp.database
        .getDb()
        .insert(watchlists)
        .values({ name: `Malformed season ${mediaType}` })
        .returning();
      vi.stubEnv("TMDB_API_KEY", "test-key");
      const fetchMock = vi.spyOn(globalThis, "fetch").mockImplementation(async (input) => {
        const url = readFetchUrl(input);
        if (url.endsWith("/season/2")) return Response.json({ invalid: "missing episodes" });
        if (url.endsWith("/season/1"))
          return Response.json({
            episodes: [
              {
                id: 891236,
                name: "Valid episode",
                season_number: 1,
                episode_number: 1,
                still_path: null,
                vote_average: 0,
              },
            ],
          });
        return Response.json({
          name: "Show",
          poster_path: null,
          seasons: [{ season_number: 1 }, { season_number: 2 }],
        });
      });
      try {
        const result = await mcp.client.callTool({
          name: "add_media_to_watchlists",
          arguments: {
            additions: [
              {
                watchlistId: watchlist.id,
                provider: "tmdb",
                mediaType,
                providerId: "891236",
                parent: { providerId: "891237" },
              },
            ],
          },
        });
        expect(result.structuredContent).toMatchObject({
          results: [{ success: false, code: "provider_unavailable", affectedCount: 0 }],
        });
        expect(
          await mcp.database
            .getDb()
            .select()
            .from(watchlistItems)
            .where(eq(watchlistItems.watchlistId, watchlist.id)),
        ).toHaveLength(0);
      } finally {
        fetchMock.mockRestore();
        vi.unstubAllEnvs();
      }
    },
  );

  it("returns a structured insertion-choice result for custom-ordered destinations", async () => {
    const { watchlists } = await import("@/db/Schema");
    const [watchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "MCP custom additions", itemOrderMode: "custom" })
      .returning();

    const result = await mcp.client.callTool({
      name: "add_media_to_watchlists",
      arguments: {
        additions: [
          { watchlistId: watchlist.id, provider: "tmdb", providerId: "553", mediaType: "movie" },
        ],
      },
    });

    expect(result.structuredContent).toMatchObject({
      results: [
        {
          success: false,
          code: "insertion_choice_required",
          message: "Choose where to insert this item in the custom order.",
          affectedCount: 0,
        },
      ],
    });
  });

  it("discovers and calls add_custom_items_to_watchlists for source-less items", async () => {
    const { watchlistItems, watchlists } = await import("@/db/Schema");
    const [watchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "MCP custom additions" })
      .returning();
    const tools = await mcp.client.listTools();
    const addCustomItems = tools.tools.find(
      (tool) => tool.name === "add_custom_items_to_watchlists",
    );

    expect(addCustomItems).toMatchObject({
      name: "add_custom_items_to_watchlists",
      annotations: { readOnlyHint: false, destructiveHint: false },
    });
    expect(addCustomItems?.description).toContain("without a provider");
    expect(addCustomItems?.inputSchema).toMatchObject({
      properties: { items: { type: "array" } },
    });
    expect(addCustomItems?.outputSchema).toMatchObject({
      properties: { results: { type: "array" } },
    });

    const result = await mcp.client.callTool({
      name: "add_custom_items_to_watchlists",
      arguments: {
        items: [
          {
            watchlistId: watchlist.id,
            title: "Local Screening",
            mediaType: "movie",
            year: "2025",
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
          code: "added",
          watchlistId: watchlist.id,
          mediaType: "movie",
          affectedCount: 1,
        },
      ],
    });
    const [item] = await mcp.database
      .getDb()
      .select()
      .from(watchlistItems)
      .where(eq(watchlistItems.watchlistId, watchlist.id));
    expect(item).toMatchObject({
      source: "custom",
      mediaType: "movie",
      title: "Local Screening",
      releaseDate: "2025",
    });
  });

  it("adds a custom episode with its supplied series metadata", async () => {
    const { watchlistItems, watchlists } = await import("@/db/Schema");
    const [watchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "MCP custom episode" })
      .returning();

    const result = await mcp.client.callTool({
      name: "add_custom_items_to_watchlists",
      arguments: {
        items: [
          {
            watchlistId: watchlist.id,
            mediaType: "episode",
            parentTitle: "Local Series",
            title: "Pilot",
            episode: "S01E01",
            releaseDate: "2026-10-04",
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
          code: "added",
          watchlistId: watchlist.id,
          mediaType: "episode",
          affectedCount: 1,
        },
      ],
    });
    const [item] = await mcp.database
      .getDb()
      .select()
      .from(watchlistItems)
      .where(eq(watchlistItems.watchlistId, watchlist.id));
    expect(item).toMatchObject({
      source: "custom",
      mediaType: "episode",
      title: "Pilot",
      parentId: "custom:local%20series",
      parentTitle: "Local Series",
      episode: "S01E01",
      releaseDate: "2026-10-04",
    });
  });

  it("requires series metadata for custom episodes", async () => {
    const { watchlists } = await import("@/db/Schema");
    const [watchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "MCP incomplete custom episode" })
      .returning();

    const result = await mcp.client.callTool({
      name: "add_custom_items_to_watchlists",
      arguments: {
        items: [{ watchlistId: watchlist.id, mediaType: "episode", title: "Pilot" }],
      },
    });

    expect(result.structuredContent).toMatchObject({
      results: [
        {
          success: false,
          code: "validation_error",
          message: "Series title is required.",
          affectedCount: 0,
        },
      ],
    });
  });

  it("preserves batch order across custom addition failures", async () => {
    const { watchlists } = await import("@/db/Schema");
    const [watchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "MCP custom partial" })
      .returning();

    const result = await mcp.client.callTool({
      name: "add_custom_items_to_watchlists",
      arguments: {
        items: [
          { watchlistId: watchlist.id, title: "Valid pick", mediaType: "book", year: "2020" },
          { watchlistId: watchlist.id, title: "   ", mediaType: "game" },
          { watchlistId: 999_999, title: "Lost", mediaType: "comic" },
        ],
      },
    });

    expect(result.isError).not.toBe(true);
    expect(result.structuredContent).toMatchObject({
      results: [
        { index: 0, success: true, code: "added", mediaType: "book", affectedCount: 1 },
        { index: 1, success: false, code: "validation_error", affectedCount: 0 },
        { index: 2, success: false, code: "not_found", affectedCount: 0 },
      ],
    });
  });

  it("rejects a malformed custom item year with a structured validation result", async () => {
    const { watchlists } = await import("@/db/Schema");
    const [watchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "MCP custom year" })
      .returning();

    const result = await mcp.client.callTool({
      name: "add_custom_items_to_watchlists",
      arguments: {
        items: [
          { watchlistId: watchlist.id, title: "Broken Year", mediaType: "movie", year: "20x5" },
        ],
      },
    });

    expect(result.isError).not.toBe(true);
    expect(result.structuredContent).toMatchObject({
      results: [
        {
          index: 0,
          success: false,
          code: "validation_error",
          message: "Release date must be YYYY or YYYY-MM-DD.",
          affectedCount: 0,
        },
      ],
    });
  });

  it("requires an insertion position for custom additions to custom-ordered watchlists", async () => {
    const { watchlists } = await import("@/db/Schema");
    const [watchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "MCP custom order", itemOrderMode: "custom" })
      .returning();

    const result = await mcp.client.callTool({
      name: "add_custom_items_to_watchlists",
      arguments: {
        items: [{ watchlistId: watchlist.id, title: "Needs position", mediaType: "movie" }],
      },
    });

    expect(result.isError).not.toBe(true);
    expect(result.structuredContent).toMatchObject({
      results: [
        {
          success: false,
          code: "insertion_choice_required",
          message: "Choose where to insert this item in the custom order.",
          affectedCount: 0,
        },
      ],
    });
  });

  it("rejects custom TV additions with the structured unsupported outcome", async () => {
    const { watchlists } = await import("@/db/Schema");
    const [watchlist] = await mcp.database
      .getDb()
      .insert(watchlists)
      .values({ name: "MCP custom TV" })
      .returning();

    const result = await mcp.client.callTool({
      name: "add_custom_items_to_watchlists",
      arguments: {
        items: [
          { watchlistId: watchlist.id, title: "Local Series", mediaType: "tv", year: "2025" },
        ],
      },
    });

    expect(result.isError).not.toBe(true);
    expect(result.structuredContent).toMatchObject({
      results: [
        {
          success: false,
          code: "unsupported",
          message: "TV shows must come from TMDB so Janus can expand them into episodes.",
          affectedCount: 0,
        },
      ],
    });
  });
});
