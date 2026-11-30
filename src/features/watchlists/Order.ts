import type { Watchlist } from "@/db/Schema";
import type { WatchlistItem } from "@/db/Schema";

export type WatchlistItemOrderMode = Watchlist["itemOrderMode"];

export type InsertionPosition = "beginning" | "end" | "before" | "after";

export function isAnchorPosition(
  position: InsertionPosition | undefined,
): position is "before" | "after" {
  return position === "before" || position === "after";
}

export type ExistingOrderItem = {
  id: number;
  customRank: number | null;
  releaseDate?: string | null;
};

export type PendingOrderItem = {
  pendingIndex: number;
  releaseDate?: string | null;
};

export type CustomOrderWrites = {
  inserts: Array<{ pendingIndex: number; rank: number }>;
  updates: Array<{ id: number; rank: number }>;
};

export type CustomOrderPlanFailure = {
  success: false;
  code: "invalid_reference";
  referenceItemId: number | null;
  message: string;
};

export type CustomOrderPlan = CustomOrderWrites | CustomOrderPlanFailure;

type OrderSlot = ExistingOrderItem | PendingOrderItem;

export function compareReleaseDates(
  left: Pick<WatchlistItem, "id" | "releaseDate">,
  right: Pick<WatchlistItem, "id" | "releaseDate">,
) {
  const releaseComparison = compareNullableReleaseDates(left.releaseDate, right.releaseDate);
  return releaseComparison || left.id - right.id;
}

function compareNullableReleaseDates(left: string | null, right: string | null): number {
  const normalizedLeft = normalizeReleaseDate(left);
  const normalizedRight = normalizeReleaseDate(right);

  if (normalizedLeft === null) return compareMissingLeftValue(normalizedRight);
  if (normalizedRight === null) return -1;
  return normalizedLeft.localeCompare(normalizedRight);
}

function normalizeReleaseDate(releaseDate: string | null | undefined) {
  const normalized = releaseDate?.trim();
  return normalized ? normalized : null;
}

function compareMissingLeftValue(right: unknown) {
  return right === null ? 0 : 1;
}

function compareNullableRanks(left: number | null, right: number | null) {
  if (left === null) return compareMissingLeftValue(right);
  if (right === null) return -1;
  return left - right;
}

export function compareItemsByOrderMode(
  left: WatchlistItem,
  right: WatchlistItem,
  itemOrderMode: WatchlistItemOrderMode,
) {
  if (itemOrderMode === "custom") {
    const rankComparison = compareNullableRanks(left.customRank, right.customRank);
    return rankComparison || compareReleaseDates(left, right);
  }

  return compareReleaseDates(left, right);
}

export function planCustomOrderInsertion({
  existingItems,
  pendingItems,
  insertionPosition,
  referenceItemId,
}: {
  existingItems: readonly ExistingOrderItem[];
  pendingItems: readonly PendingOrderItem[];
  insertionPosition: InsertionPosition;
  referenceItemId?: number;
}): CustomOrderPlan {
  if (pendingItems.length === 0) {
    return { inserts: [], updates: [] };
  }

  const finalOrder = buildFinalOrder(
    existingItems,
    pendingItems,
    insertionPosition,
    referenceItemId,
  );
  if (!Array.isArray(finalOrder)) {
    return finalOrder;
  }
  return assignDifferentialRanks(finalOrder, existingItems);
}

function buildFinalOrder(
  existingItems: readonly ExistingOrderItem[],
  pendingItems: readonly PendingOrderItem[],
  insertionPosition: InsertionPosition,
  referenceItemId: number | undefined,
): OrderSlot[] | CustomOrderPlanFailure {
  const spliceIndex = computeSpliceIndex(existingItems, insertionPosition, referenceItemId);
  if (typeof spliceIndex !== "number") {
    return spliceIndex;
  }
  const nextOrder: OrderSlot[] = [...existingItems];
  nextOrder.splice(spliceIndex, 0, ...pendingItems);
  return nextOrder;
}

function computeSpliceIndex(
  currentOrder: readonly ExistingOrderItem[],
  insertionPosition: InsertionPosition,
  referenceItemId: number | undefined,
): number | CustomOrderPlanFailure {
  if (!isAnchorPosition(insertionPosition)) {
    return insertionPosition === "beginning" ? 0 : currentOrder.length;
  }
  return anchoredSpliceIndex(currentOrder, insertionPosition, referenceItemId);
}

function anchoredSpliceIndex(
  currentOrder: readonly ExistingOrderItem[],
  direction: "before" | "after",
  referenceItemId: number | undefined,
): number | CustomOrderPlanFailure {
  if (referenceItemId === undefined) {
    return invalidReferenceFailure(null);
  }
  return referenceSpliceIndex(currentOrder, referenceItemId, direction);
}

function referenceSpliceIndex(
  currentOrder: readonly ExistingOrderItem[],
  referenceItemId: number,
  direction: "before" | "after",
): number | CustomOrderPlanFailure {
  const referenceIndex = currentOrder.findIndex(
    (item) => item.id === referenceItemId && item.customRank !== null,
  );
  if (referenceIndex === -1) {
    return invalidReferenceFailure(referenceItemId);
  }
  return referenceIndex + Number(direction === "after");
}

function invalidReferenceFailure(referenceItemId: number | null): CustomOrderPlanFailure {
  return {
    success: false,
    code: "invalid_reference",
    referenceItemId,
    message:
      referenceItemId === null
        ? "Reference item is required for anchored insertion."
        : `Reference item ${referenceItemId} is not in this watchlist.`,
  };
}

function assignDifferentialRanks(
  ordered: OrderSlot[],
  existingItems: readonly ExistingOrderItem[],
): CustomOrderWrites {
  const previousRanks = new Map(existingItems.map((item) => [item.id, item.customRank]));
  const inserts: CustomOrderWrites["inserts"] = [];
  const updates: CustomOrderWrites["updates"] = [];

  for (const [index, item] of ordered.entries()) {
    recordRankAssignment(item, index + 1, previousRanks, inserts, updates);
  }

  return { inserts, updates };
}

function recordRankAssignment(
  item: OrderSlot,
  rank: number,
  previousRanks: Map<number, number | null>,
  inserts: CustomOrderWrites["inserts"],
  updates: CustomOrderWrites["updates"],
) {
  if ("pendingIndex" in item) {
    inserts.push({ pendingIndex: item.pendingIndex, rank });
    return;
  }
  if (previousRanks.get(item.id) !== rank) {
    updates.push({ id: item.id, rank });
  }
}
