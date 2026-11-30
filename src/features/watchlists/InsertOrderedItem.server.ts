import { watchlistItems } from "@/db/Schema";
import type { DatabaseTransaction } from "@/db/Db.server";
import { asc, eq } from "drizzle-orm";
import {
  planCustomOrderInsertion,
  type CustomOrderPlan,
  type InsertionPosition,
} from "@/features/watchlists/Order";
import { customRankOrder } from "@/features/watchlists/Order.server";
import { applyCustomOrderWrites } from "@/features/watchlists/ApplyCustomOrder.server";

export type { InsertionPosition };

export class InsertItemReferenceError extends Error {
  constructor(public referenceItemId: number | null) {
    super(
      referenceItemId === null
        ? "Reference item is required for anchored insertion."
        : `Reference item ${referenceItemId} cannot anchor this insertion.`,
    );
  }
}

export type ItemInsertFields = Omit<
  typeof watchlistItems.$inferSelect,
  "id" | "watchlistId" | "customRank"
>;

export function insertItemWithCustomOrder(
  transaction: DatabaseTransaction,
  insertFields: ItemInsertFields,
  destinationId: number,
  position: InsertionPosition,
  referenceItemId?: number,
): void {
  const plan = planSingleItemInsertion(
    transaction,
    insertFields,
    destinationId,
    position,
    referenceItemId,
  );
  applyCustomOrderWrites(transaction, destinationId, requireSuccessfulPlan(plan), () => ({
    watchlistId: destinationId,
    ...insertFields,
  }));
}

function planSingleItemInsertion(
  transaction: DatabaseTransaction,
  insertFields: ItemInsertFields,
  destinationId: number,
  position: InsertionPosition,
  referenceItemId: number | undefined,
) {
  return planCustomOrderInsertion({
    existingItems: fetchExistingItems(transaction, destinationId),
    pendingItems: [{ pendingIndex: 0, releaseDate: insertFields.releaseDate }],
    insertionPosition: position,
    referenceItemId,
  });
}

export function requireSuccessfulPlan(plan: CustomOrderPlan) {
  if (isPlanFailure(plan)) {
    throw new InsertItemReferenceError(plan.referenceItemId);
  }
  return plan;
}

function isPlanFailure(
  plan: CustomOrderPlan,
): plan is Extract<CustomOrderPlan, { success: false }> {
  return "success" in plan;
}

function fetchExistingItems(transaction: DatabaseTransaction, destinationId: number) {
  return transaction
    .select({
      id: watchlistItems.id,
      releaseDate: watchlistItems.releaseDate,
      customRank: watchlistItems.customRank,
    })
    .from(watchlistItems)
    .where(eq(watchlistItems.watchlistId, destinationId))
    .orderBy(...customRankOrder, asc(watchlistItems.id))
    .all();
}
