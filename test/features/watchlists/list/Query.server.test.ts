import { describe, it, expect, beforeAll, beforeEach, afterAll } from "vitest";
import * as schema from "@/db/Schema";
import { resetTestDb, setTestDb } from "@/db/Db.server";
import { createIsolatedTestDb, type IsolatedTestDb } from "@test/IsolatedDb";
import { clearTestDb } from "@test/support/ResetTestDb";
import {
  listWatchlistSummaries,
  listWatchlistSummaryPage,
  searchWatchlistSummaryPage,
} from "@/features/watchlists/list/Query.server";

let testDb: Awaited<ReturnType<typeof createIsolatedTestDb>>;
let db: IsolatedTestDb;
const { watchlists, watchlistItems } = schema;

beforeAll(async () => {
  testDb = await createIsolatedTestDb();
  db = testDb.db;
  setTestDb(db);
});

afterAll(() => {
  resetTestDb();
  testDb.close();
});

beforeEach(async () => {
  await clearTestDb(db);
});

describe("listWatchlistSummaries", () => {
  it("returns enriched watchlists with progress, next unwatched item, and cover selection", async () => {
    const [list] = await db.insert(watchlists).values({ name: "Movies and Shows" }).returning();

    await db.insert(watchlistItems).values([
      {
        watchlistId: list.id,
        tmdbId: "watched-1",
        source: "tmdb",
        mediaType: "movie",
        title: "Already Watched",
        posterPath: "/watched.jpg",
        releaseDate: "2024-03-01",
        isWatched: true,
      },
      {
        watchlistId: list.id,
        tmdbId: "next-1",
        source: "tmdb",
        mediaType: "episode",
        title: "Next Up",
        parentTitle: "Series",
        episode: "2",
        posterPath: "/next.jpg",
        releaseDate: "2024-04-01",
        isWatched: false,
      },
      {
        watchlistId: list.id,
        tmdbId: "later-1",
        source: "tmdb",
        mediaType: "movie",
        title: "Later",
        posterPath: "/later.jpg",
        releaseDate: "2024-05-01",
        isWatched: false,
      },
    ]);

    const summaries = await listWatchlistSummaries();

    expect(summaries).toHaveLength(1);
    expect(summaries[0]).toMatchObject({
      id: list.id,
      name: "Movies and Shows",
      stats: {
        totalItems: 3,
        watchedItems: 1,
        progress: 33,
        coverImage: "/next.jpg",
        coverMediaType: "episode",
      },
    });
    expect(summaries[0].stats.nextUnwatched).toMatchObject({
      title: "Next Up",
      parentTitle: "Series",
      episode: "2",
    });
  });

  it("defaults omitted isWatched to false for summary selection", async () => {
    const [list] = await db.insert(watchlists).values({ name: "Default Imports" }).returning();

    await db.insert(watchlistItems).values([
      {
        watchlistId: list.id,
        tmdbId: "default-unwatched",
        source: "tmdb",
        mediaType: "movie",
        title: "Default Next",
        posterPath: "/default.jpg",
        releaseDate: "2024-01-01",
      },
      {
        watchlistId: list.id,
        tmdbId: "watched",
        source: "tmdb",
        mediaType: "movie",
        title: "Watched Later",
        posterPath: "/watched.jpg",
        releaseDate: "2024-02-01",
        isWatched: true,
      },
    ]);

    const [summary] = await listWatchlistSummaries();

    expect(summary.stats).toMatchObject({
      totalItems: 2,
      watchedItems: 1,
      progress: 50,
      coverImage: "/default.jpg",
      coverMediaType: "movie",
    });
    expect(summary.stats.nextUnwatched?.title).toBe("Default Next");
    expect(summary.stats.nextUnwatched?.isWatched).toBe(false);
  });

  it("respects supported sort orders", async () => {
    await db.insert(watchlists).values([
      {
        name: "Created First",
        createdAt: "2024-01-01 00:00:00",
      },
      {
        name: "Watched Most Recently",
        createdAt: "2024-02-01 00:00:00",
        lastWatchedAt: "2024-03-10 00:00:00",
        lastItemAddedAt: "2024-02-15 00:00:00",
      },
      {
        name: "Added Most Recently",
        createdAt: "2024-03-01 00:00:00",
        lastWatchedAt: "2024-01-15 00:00:00",
        lastItemAddedAt: "2024-04-20 00:00:00",
      },
    ]);

    const byCreatedAt = await listWatchlistSummaries({
      orderBy: "createdAt",
      order: "asc",
    });
    const byLastWatched = await listWatchlistSummaries({
      orderBy: "lastWatched",
      order: "desc",
    });
    const byLastAdded = await listWatchlistSummaries({
      orderBy: "lastAdded",
      order: "desc",
    });

    expect(byCreatedAt.map((watchlist) => watchlist.name)).toEqual([
      "Created First",
      "Watched Most Recently",
      "Added Most Recently",
    ]);
    expect(byLastWatched.map((watchlist) => watchlist.name)).toEqual([
      "Watched Most Recently",
      "Added Most Recently",
      "Created First",
    ]);
    expect(byLastAdded.map((watchlist) => watchlist.name)).toEqual([
      "Added Most Recently",
      "Watched Most Recently",
      "Created First",
    ]);
  });

  it("summarizes each watchlist independently when many items exist", async () => {
    const [firstList] = await db.insert(watchlists).values({ name: "Large A" }).returning();
    const [secondList] = await db.insert(watchlists).values({ name: "Large B" }).returning();

    await db.insert(watchlistItems).values([
      {
        watchlistId: firstList.id,
        tmdbId: "a-1",
        source: "tmdb",
        mediaType: "movie",
        title: "A Watched",
        releaseDate: "2024-01-01",
        isWatched: true,
      },
      {
        watchlistId: firstList.id,
        tmdbId: "a-2",
        source: "tmdb",
        mediaType: "movie",
        title: "A Next",
        releaseDate: "2024-02-01",
        isWatched: false,
      },
      {
        watchlistId: secondList.id,
        tmdbId: "b-1",
        source: "tmdb",
        mediaType: "movie",
        title: "B First",
        releaseDate: "2024-03-01",
        isWatched: false,
      },
      {
        watchlistId: secondList.id,
        tmdbId: "b-2",
        source: "tmdb",
        mediaType: "movie",
        title: "B Second",
        releaseDate: "2024-04-01",
        isWatched: false,
      },
    ]);

    const summaries = await listWatchlistSummaries({ orderBy: "createdAt", order: "asc" });

    expect(summaries).toHaveLength(2);
    expect(summaries[0]).toMatchObject({
      name: "Large A",
      stats: { totalItems: 2, watchedItems: 1, progress: 50 },
    });
    expect(summaries[0].stats.nextUnwatched?.title).toBe("A Next");
    expect(summaries[1]).toMatchObject({
      name: "Large B",
      stats: { totalItems: 2, watchedItems: 0, progress: 0 },
    });
    expect(summaries[1].stats.nextUnwatched?.title).toBe("B First");
  });
});

describe("listWatchlistSummaryPage", () => {
  it("loads summaries only for the requested page", async () => {
    await db.insert(watchlists).values([
      { name: "First", createdAt: "2024-01-01 00:00:00" },
      { name: "Second", createdAt: "2024-01-02 00:00:00" },
      { name: "Third", createdAt: "2024-01-03 00:00:00" },
    ]);

    const page = await listWatchlistSummaryPage({
      orderBy: "createdAt",
      order: "asc",
      pageSize: 1,
    });

    expect(page.watchlists.map((watchlist) => watchlist.name)).toEqual(["First"]);
    expect(page.nextCursor).toEqual(expect.any(String));

    const nextPage = await listWatchlistSummaryPage({
      orderBy: "createdAt",
      order: "asc",
      pageSize: 1,
      cursor: page.nextCursor,
    });
    expect(nextPage.watchlists.map((watchlist) => watchlist.name)).toEqual(["Second"]);
  });
});

describe("searchWatchlistSummaryPage", () => {
  it("matches a partial watchlist name without searching descriptions or item contents", async () => {
    const [matchingWatchlist] = await db
      .insert(watchlists)
      .values({ name: "Weekend Movies", description: "A weekend-only description" })
      .returning();
    const [descriptionMatch] = await db
      .insert(watchlists)
      .values({ name: "Classics", description: "Weekend recommendations" })
      .returning();
    const [itemMatch] = await db.insert(watchlists).values({ name: "Books" }).returning();

    await db.insert(watchlistItems).values({
      watchlistId: itemMatch.id,
      tmdbId: "weekend-item",
      source: "tmdb",
      mediaType: "movie",
      title: "Weekend at Bernie's",
    });

    const page = await searchWatchlistSummaryPage({ query: "WEEKEND" });

    expect(page.watchlists.map((watchlist) => watchlist.id)).toEqual([matchingWatchlist.id]);
    expect(page.watchlists[0]).toMatchObject({
      id: matchingWatchlist.id,
      name: "Weekend Movies",
      description: "A weekend-only description",
    });
    expect(page.watchlists.map((watchlist) => watchlist.id)).not.toContain(descriptionMatch.id);
    expect(page.watchlists.map((watchlist) => watchlist.id)).not.toContain(itemMatch.id);
  });

  it("matches Unicode case-insensitively", async () => {
    await db.insert(watchlists).values({ name: "Été en France" });

    const page = await searchWatchlistSummaryPage({ query: "ÉTÉ" });

    expect(page.watchlists.map((watchlist) => watchlist.name)).toEqual(["Été en France"]);
  });

  it("rejects a cursor issued for another search query", async () => {
    await db.insert(watchlists).values([
      { name: "Archive One", createdAt: "2024-01-01 00:00:00" },
      { name: "Archive Two", createdAt: "2024-01-02 00:00:00" },
      { name: "Other Archive", createdAt: "2024-01-03 00:00:00" },
    ]);

    const page = await searchWatchlistSummaryPage({
      query: "archive",
      orderBy: "createdAt",
      order: "asc",
      pageSize: 1,
    });

    await expect(
      searchWatchlistSummaryPage({
        query: "other",
        orderBy: "createdAt",
        order: "asc",
        pageSize: 1,
        cursor: page.nextCursor,
      }),
    ).rejects.toThrow("Invalid watchlist cursor.");
  });
});
