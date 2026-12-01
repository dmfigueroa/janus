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
  updates.forEach(({ id, rank }) => {
    transaction
      .update(watchlistItems)
      .set({ customRank: rank })
      .where(and(eq(watchlistItems.id, id), eq(watchlistItems.watchlistId, watchlistId)))
      .run();
  });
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
  chunkValues(values, DB_INSERT_CHUNK_SIZE).forEach((chunk) => {
    transaction.insert(watchlistItems).values(chunk).run();
  });
}

export function chunkValues<Value>(values: readonly Value[], chunkSize: number): Value[][] {
  return Array.from({ length: Math.ceil(values.length / chunkSize) }, (_, chunkIndex) =>
    values.slice(chunkIndex * chunkSize, (chunkIndex + 1) * chunkSize),
  );
}
