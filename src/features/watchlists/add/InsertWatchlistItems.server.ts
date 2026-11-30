import type { WatchlistWriteFailureCode } from "./AdditionOutcome";
import { getDb, type DatabaseTransaction } from "@/db/Db.server";
import { watchlistItems } from "@/db/Schema";
import { asc, eq } from "drizzle-orm";
import {
  getWatchlistById,
  markLastItemAddedInTransaction,
} from "@/features/watchlists/Repository.server";
import { customRankOrder } from "@/features/watchlists/Order.server";
import type { InsertionPosition } from "@/features/watchlists/Order";
import {
  applyCustomOrderWrites,
  DB_INSERT_CHUNK_SIZE,
} from "@/features/watchlists/ApplyCustomOrder.server";
import type { AddToWatchlistInsertionPosition } from "./Mutation";
import { validateAdditionDestination } from "./AdditionDestination";
import {
  computeCustomOrderInsertion,
  type OrderedPendingWatchlistItem,
  type PendingWatchlistItem,
} from "./InsertionOrder";

export type PersistAddedItemsResult =
  | { success: true; insertedCount: number }
  | {
      success: false;
      code: Extract<
        WatchlistWriteFailureCode,
        "not_found" | "insertion_choice_required" | "not_custom_mode" | "invalid_reference"
      >;
      message: string;
    };

export async function persistAddedItems({
  watchlistId,
  items,
  insertionPosition,
  referenceItemId,
}: {
  watchlistId: number;
  items: PendingWatchlistItem[];
  insertionPosition?: AddToWatchlistInsertionPosition;
  referenceItemId?: number;
}): Promise<PersistAddedItemsResult> {
  if (items.length === 0) {
    return { success: true, insertedCount: 0 } as const;
  }

  const db = getDb();

  return db.transaction((transaction) =>
    persistWatchlistItems({ transaction, watchlistId, items, insertionPosition, referenceItemId }),
  );
}

function persistWatchlistItems({
  transaction,
  watchlistId,
  items,
  insertionPosition,
  referenceItemId,
}: {
  transaction: DatabaseTransaction;
  watchlistId: number;
  items: PendingWatchlistItem[];
  insertionPosition?: AddToWatchlistInsertionPosition;
  referenceItemId?: number;
}): PersistAddedItemsResult {
  const watchlist = getWatchlistById(watchlistId, transaction);

  const validationFailure = validateAdditionDestination({ watchlist, insertionPosition });
  if (validationFailure) {
    return { success: false, code: validationFailure.code, message: validationFailure.message };
  }

  const result = insertItemsByOrderMode({
    transaction,
    watchlistId,
    items,
    itemOrderMode: watchlist!.itemOrderMode,
    insertionPosition,
    referenceItemId,
  });

  markLastItemAdded(transaction, watchlistId, result);
  return result;
}

function markLastItemAdded(
  transaction: DatabaseTransaction,
  watchlistId: number,
  result: PersistAddedItemsResult,
) {
  if (!result.success || result.insertedCount === 0) {
    return;
  }

  markLastItemAddedInTransaction(transaction, watchlistId);
}

function insertItemsByOrderMode({
  transaction,
  watchlistId,
  items,
  itemOrderMode,
  insertionPosition,
  referenceItemId,
}: {
  transaction: DatabaseTransaction;
  watchlistId: number;
  items: PendingWatchlistItem[];
  itemOrderMode: "release" | "custom";
  insertionPosition?: AddToWatchlistInsertionPosition;
  referenceItemId?: number;
}): PersistAddedItemsResult {
  if (itemOrderMode === "custom") {
    return insertWithCustomOrder({
      transaction,
      watchlistId,
      items,
      insertionPosition: insertionPosition!,
      referenceItemId,
    });
  }

  return insertWithReleaseDateOrder({ transaction, items });
}

function insertWithReleaseDateOrder({
  transaction,
  items,
}: {
  transaction: DatabaseTransaction;
  items: PendingWatchlistItem[];
}): PersistAddedItemsResult {
  let insertedCount = 0;
  for (let index = 0; index < items.length; index += DB_INSERT_CHUNK_SIZE) {
    const chunk = items.slice(index, index + DB_INSERT_CHUNK_SIZE);
    const inserted = transaction
      .insert(watchlistItems)
      .values(chunk)
      .onConflictDoNothing()
      .returning({ id: watchlistItems.id })
      .all();
    insertedCount += inserted.length;
  }

  return { success: true, insertedCount } as const;
}

function insertWithCustomOrder({
  transaction,
  watchlistId,
  items,
  insertionPosition,
  referenceItemId,
}: {
  transaction: DatabaseTransaction;
  watchlistId: number;
  items: PendingWatchlistItem[];
  insertionPosition: AddToWatchlistInsertionPosition;
  referenceItemId?: number;
}): PersistAddedItemsResult {
  const existingItems = transaction
    .select({
      id: watchlistItems.id,
      tmdbId: watchlistItems.tmdbId,
      mediaType: watchlistItems.mediaType,
      releaseDate: watchlistItems.releaseDate,
      customRank: watchlistItems.customRank,
    })
    .from(watchlistItems)
    .where(eq(watchlistItems.watchlistId, watchlistId))
    .orderBy(...customRankOrder, asc(watchlistItems.id))
    .all();

  const writes = computeCustomOrderInsertion({
    existingItems,
    pendingItems: items,
    insertionPosition: insertionPosition as InsertionPosition,
    referenceItemId,
  });

  if (!writes) {
    return { success: true, insertedCount: 0 } as const;
  }

  if ("failure" in writes) {
    return writes.failure;
  }

  const pendingByIndex = indexPendingItems(writes.pendingItems);
  const insertedCount = applyCustomOrderWrites(transaction, watchlistId, writes, (pendingIndex) => {
    const item = pendingByIndex.get(pendingIndex);
    if (!item) {
      throw new Error(`Missing pending item for index ${pendingIndex}`);
    }
    return item;
  });

  return { success: true, insertedCount } as const;
}

function indexPendingItems(pendingItems: OrderedPendingWatchlistItem[]) {
  return new Map(
    pendingItems.map((item) => {
      const { pendingIndex, ...fields } = item;
      return [pendingIndex, fields] as const;
    }),
  );
}
