import { afterAll, beforeAll, beforeEach, describe, expect, it } from "vitest";
import { resetTestDb, setTestDb } from "@/db/Db.server";
import { clearTestDb } from "@test/support/ResetTestDb";
import { createIsolatedTestDb, type IsolatedTestDb } from "@test/IsolatedDb";
import {
  createTestWatchlist,
  createTestWatchlistItem,
} from "@test/features/watchlists/test/WatchlistTestData.server";
import { deleteWatchlistMutation } from "@/features/watchlists/delete/DeleteWatchlist.server";
import { getWatchlistDetail as readWatchlistDetail } from "@/features/watchlists/detail/Query.server";
import { listWatchlistSummaries as listWatchlists } from "@/features/watchlists/list/Query.server";

let testDb: Awaited<ReturnType<typeof createIsolatedTestDb>>;
let db: IsolatedTestDb;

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

describe("delete watchlist mutation", () => {
  it("removes a watchlist and its items from read flows", async () => {
    const watchlist = await createTestWatchlist(db, {
      name: "Archive",
      description: "Ready to remove",
    });
    await createTestWatchlistItem(db, {
      watchlistId: watchlist.id,
      tmdbId: "movie-1",
      source: "tmdb",
      mediaType: "movie",
      title: "Gone Soon",
      releaseDate: "2024-01-01",
    });

    await deleteWatchlistMutation({ id: watchlist.id });

    await expect(listWatchlists()).resolves.toEqual([]);
    await expect(readWatchlistDetail({ watchlistId: watchlist.id })).resolves.toBeNull();
  });

  it("returns a structured not-found result without deleting another watchlist", async () => {
    const watchlist = await createTestWatchlist(db, { name: "Keep me" });

    await expect(deleteWatchlistMutation({ id: 999_999 })).resolves.toEqual({
      success: false,
      message: "Watchlist not found.",
    });
    await expect(readWatchlistDetail({ watchlistId: watchlist.id })).resolves.toMatchObject({
      watchlist: { id: watchlist.id, name: "Keep me" },
    });
  });
});
