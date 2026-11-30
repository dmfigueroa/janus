import { watchlistItems } from "@/db/Schema";
import type { DatabaseTransaction } from "@/db/Db.server";
import { and, eq } from "drizzle-orm";
import type { CustomOrderWrites } from "@/features/watchlists/Order";

export const DB_INSERT_CHUNK_SIZE = 50;

export type CustomOrderInsertValues = Omit<
  typeof watchlistItems.$inferInsert,
  "id" | "customRank"
> & {
  customRank?: number | null;
};

export function applyCustomOrderWrites(
  transaction: DatabaseTransaction,
  watchlistId: number,
  writes: CustomOrderWrites,
  insertValuesForPendingIndex: (pendingIndex: number) => CustomOrderInsertValues,
): number {
  applyRankUpdates(transaction, watchlistId, writes.updates);
  insertPendingItems(transaction, writes.inserts, insertValuesForPendingIndex);
  return writes.inserts.length;
}

function applyRankUpdates(
  transaction: DatabaseTransaction,
  watchlistId: number,
  updates: CustomOrderWrites["updates"],
) {
  for (const { id, rank } of updates) {
    transaction
      .update(watchlistItems)
      .set({ customRank: rank })
      .where(and(eq(watchlistItems.id, id), eq(watchlistItems.watchlistId, watchlistId)))
      .run();
  }
}

function insertPendingItems(
  transaction: DatabaseTransaction,
  inserts: CustomOrderWrites["inserts"],
  insertValuesForPendingIndex: (pendingIndex: number) => CustomOrderInsertValues,
) {
  const values = inserts.map(({ pendingIndex, rank }) => ({
    ...insertValuesForPendingIndex(pendingIndex),
    customRank: rank,
  }));
  insertWatchlistItemChunks(transaction, values);
}

export function insertWatchlistItemChunks(
  transaction: DatabaseTransaction,
  values: Array<typeof watchlistItems.$inferInsert>,
) {
  for (let index = 0; index < values.length; index += DB_INSERT_CHUNK_SIZE) {
    const chunk = values.slice(index, index + DB_INSERT_CHUNK_SIZE);
    transaction.insert(watchlistItems).values(chunk).run();
  }
}
