import { afterAll, beforeAll, beforeEach, describe, expect, it } from "vitest";
import { resetTestDb, setTestDb } from "@/db/Db.server";
import { createIsolatedTestDb, type IsolatedTestDb } from "@test/IsolatedDb";
import { clearTestDb } from "@test/support/ResetTestDb";
import { createWatchlistMutation } from "@/features/watchlists/create/Mutation.server";
import { listWatchlistSummaries } from "@/features/watchlists/list/Query.server";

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

describe("create watchlist mutation", () => {
  it("creates a watchlist that appears in list reads", async () => {
    await createWatchlistMutation({
      name: "Weekend Movies",
      description: "Shortlist for Friday night",
    });

    await expect(listWatchlistSummaries()).resolves.toMatchObject([
      {
        name: "Weekend Movies",
        description: "Shortlist for Friday night",
        stats: {
          totalItems: 0,
          watchedItems: 0,
          progress: 0,
          nextUnwatched: null,
        },
      },
    ]);
  });

  it("supports a custom item order mode", async () => {
    await createWatchlistMutation({ name: "Custom Order List", itemOrderMode: "custom" });

    await expect(listWatchlistSummaries()).resolves.toMatchObject([
      { name: "Custom Order List", itemOrderMode: "custom" },
    ]);
  });

  it("sets lastWatchedAt when creating a watchlist", async () => {
    await createWatchlistMutation({ name: "Fresh List" });

    const [summary] = await listWatchlistSummaries();
    expect(summary?.lastWatchedAt).toEqual(expect.any(String));
  });

  it("trims names and rejects whitespace-only names at the schema boundary", async () => {
    const { createWatchlistSchema } = await import("@/features/watchlists/create/Mutation");

    expect(createWatchlistSchema.parse({ name: "  Trimmed List  " })).toEqual({
      name: "Trimmed List",
    });
    expect(createWatchlistSchema.safeParse({ name: "   " }).success).toBe(false);
  });
});
