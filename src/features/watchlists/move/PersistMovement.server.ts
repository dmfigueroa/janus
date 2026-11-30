import { getDb, type DatabaseTransaction } from "@/db/Db.server";
import { watchlistItems } from "@/db/Schema";
import { eq } from "drizzle-orm";
import {
  insertItemWithCustomOrder,
  type InsertionPosition,
  type ItemInsertFields,
} from "@/features/watchlists/InsertOrderedItem.server";
import { markLastItemAddedInTransaction } from "@/features/watchlists/Repository.server";
import {
  applyAnchoredGroupInsertion,
  type GroupItemInsertFields,
} from "./AnchoredGroupInsertion.server";
import { assertMoveAllowed } from "./MoveWriteGuards.server";
import type { MoveDestination } from "./MoveWatchlistItems.server";

type WatchlistItemRow = typeof watchlistItems.$inferSelect;

type MoveInput = {
  destinationWatchlistId: number;
  position?: InsertionPosition;
  referenceItemId?: number;
};

export function executeMove(
  db: ReturnType<typeof getDb>,
  item: WatchlistItemRow,
  destination: MoveDestination,
  input: MoveInput,
) {
  return db.transaction((transaction) => {
    const resolvedDestination = assertMoveAllowed(transaction, [item], destination, input, true);
    deleteItemFromSource(transaction, item.id);
    insertItemIntoDestination(
      transaction,
      itemAsInsertFields(item),
      resolvedDestination,
      input.position,
      input.referenceItemId,
    );
    markLastItemAddedInTransaction(transaction, resolvedDestination.id);
  });
}

export function executeGroupMove(
  db: ReturnType<typeof getDb>,
  items: WatchlistItemRow[],
  destination: MoveDestination,
  input: MoveInput,
) {
  return db.transaction((transaction) => {
    const resolvedDestination = assertMoveAllowed(transaction, items, destination, input, false);
    if (resolvedDestination.itemOrderMode !== "custom") {
      moveGroupByAppendInTransaction(transaction, items, resolvedDestination);
      return;
    }
    moveGroupWithAnchorInTransaction(transaction, items, resolvedDestination, input);
  });
}

function moveGroupByAppendInTransaction(
  transaction: DatabaseTransaction,
  items: WatchlistItemRow[],
  destination: MoveDestination,
) {
  for (const item of items) {
    deleteItemFromSource(transaction, item.id);
    insertItemIntoDestination(transaction, itemAsInsertFields(item), destination);
  }
  markLastItemAddedInTransaction(transaction, destination.id);
}

function moveGroupWithAnchorInTransaction(
  transaction: DatabaseTransaction,
  items: WatchlistItemRow[],
  destination: MoveDestination,
  input: MoveInput,
) {
  for (const item of items) {
    deleteItemFromSource(transaction, item.id);
  }
  applyAnchoredGroupInsertion(
    transaction,
    items,
    { id: destination.id },
    input.position,
    input.referenceItemId,
    itemAsInsertFields,
  );
  markLastItemAddedInTransaction(transaction, destination.id);
}

function deleteItemFromSource(transaction: DatabaseTransaction, itemId: number) {
  transaction.delete(watchlistItems).where(eq(watchlistItems.id, itemId)).run();
}

function insertItemIntoDestination(
  transaction: DatabaseTransaction,
  insertFields: ItemInsertFields,
  destination: MoveDestination,
  position?: InsertionPosition,
  referenceItemId?: number,
) {
  if (destination.itemOrderMode !== "custom") {
    insertAtEnd(transaction, insertFields, destination.id);
    return;
  }
  insertItemWithCustomOrder(
    transaction,
    insertFields,
    destination.id,
    position ?? "end",
    referenceItemId,
  );
}

function insertAtEnd(
  transaction: DatabaseTransaction,
  insertFields: ItemInsertFields,
  destinationId: number,
) {
  transaction
    .insert(watchlistItems)
    .values({ watchlistId: destinationId, ...insertFields })
    .run();
}

function itemAsInsertFields(item: WatchlistItemRow): GroupItemInsertFields {
  return {
    tmdbId: item.tmdbId,
    source: item.source,
    mediaType: item.mediaType,
    title: item.title,
    parentId: item.parentId,
    parentTitle: item.parentTitle,
    season: item.season,
    episode: item.episode,
    posterPath: item.posterPath,
    releaseDate: item.releaseDate,
    voteAverage: item.voteAverage,
    runtime: item.runtime,
    isWatched: Boolean(item.isWatched),
    authors: item.authors,
    addedAt: item.addedAt,
  };
}
