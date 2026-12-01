import type { DatabaseTransaction } from "@/db/Db.server";
import { watchlistItems } from "@/db/Schema";
import type { ExistingOrderItem, InsertionPosition } from "@/features/watchlists/Order";
import { planCustomOrderInsertion } from "@/features/watchlists/Order";
import { and, asc, eq } from "drizzle-orm";
import { customRankOrder } from "@/features/watchlists/Order.server";
import { requireSuccessfulPlan } from "@/features/watchlists/InsertOrderedItem.server";
import { applyCustomOrderWrites } from "@/features/watchlists/ApplyCustomOrder.server";

type WatchlistItemRow = typeof watchlistItems.$inferSelect;

export type GroupInsertionDestination = {
  id: number;
};

export type GroupItemInsertFields = Omit<
  typeof watchlistItems.$inferSelect,
  "id" | "watchlistId" | "customRank"
> & {
  addedAt: string;
};

export function applyAnchoredGroupInsertion(
  transaction: DatabaseTransaction,
  items: WatchlistItemRow[],
  destination: GroupInsertionDestination,
  position: InsertionPosition | undefined,
  referenceItemId: number | undefined,
  buildItemInsertFields: (item: WatchlistItemRow) => GroupItemInsertFields,
): void {
  const existingItems = fetchExistingItems(transaction, destination.id);
  if (items.length === 0) {
    renumberExistingOnly(transaction, destination.id, existingItems);
    return;
  }
  applyGroupedInsertion(
    transaction,
    items,
    destination.id,
    existingItems,
    position,
    referenceItemId,
    buildItemInsertFields,
  );
}

function applyGroupedInsertion(
  transaction: DatabaseTransaction,
  items: WatchlistItemRow[],
  destinationId: number,
  existingItems: ExistingOrderItem[],
  position: InsertionPosition | undefined,
  referenceItemId: number | undefined,
  buildItemInsertFields: (item: WatchlistItemRow) => GroupItemInsertFields,
) {
  const plan = requireSuccessfulPlan(
    planCustomOrderInsertion({
      existingItems,
      pendingItems: items.map((item, pendingIndex) => ({
        pendingIndex,
        releaseDate: item.releaseDate,
      })),
      insertionPosition: position ?? "end",
      referenceItemId,
    }),
  );
  applyCustomOrderWrites(transaction, destinationId, plan, (pendingIndex) => ({
    ...buildItemInsertFields(items[pendingIndex]!),
    watchlistId: destinationId,
  }));
}

function renumberExistingOnly(
  transaction: DatabaseTransaction,
  destinationId: number,
  existingItems: Array<{ id: number; customRank: number | null }>,
) {
  existingItems.forEach((item, index) => {
    const rank = index + 1;
    if (item.customRank === rank) {
      return;
    }
    transaction
      .update(watchlistItems)
      .set({ customRank: rank })
      .where(and(eq(watchlistItems.id, item.id), eq(watchlistItems.watchlistId, destinationId)))
      .run();
  });
}

function fetchExistingItems(transaction: DatabaseTransaction, destinationId: number) {
  return transaction
    .select({
      id: watchlistItems.id,
      customRank: watchlistItems.customRank,
      releaseDate: watchlistItems.releaseDate,
    })
    .from(watchlistItems)
    .where(eq(watchlistItems.watchlistId, destinationId))
    .orderBy(...customRankOrder, asc(watchlistItems.id))
    .all();
}
