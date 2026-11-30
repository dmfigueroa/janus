import type { InsertWatchlistItem, WatchlistItem } from "@/db/Schema";
import { toWatchlistItemKey } from "@/features/watchlists/ItemKey";
import {
  compareReleaseDates,
  planCustomOrderInsertion,
  type CustomOrderPlanFailure,
  type CustomOrderWrites,
  type InsertionPosition,
} from "@/features/watchlists/Order";

export type PendingWatchlistItem = InsertWatchlistItem;

export type PersistedWatchlistItem = Pick<
  WatchlistItem,
  "id" | "tmdbId" | "mediaType" | "releaseDate" | "customRank"
>;

type HasReleaseDate = { releaseDate?: string | null };

export type OrderedPendingWatchlistItem = PendingWatchlistItem & { pendingIndex: number };

export type CustomOrderInsertion =
  | (CustomOrderWrites & { pendingItems: OrderedPendingWatchlistItem[] })
  | null
  | { failure: { success: false; code: "invalid_reference"; message: string } };

export function computeCustomOrderInsertion({
  existingItems,
  pendingItems,
  insertionPosition,
  referenceItemId,
}: {
  existingItems: PersistedWatchlistItem[];
  pendingItems: PendingWatchlistItem[];
  insertionPosition: InsertionPosition;
  referenceItemId?: number;
}): CustomOrderInsertion {
  const dedupedItems = dedupePendingItems(pendingItems, existingItems);
  if (dedupedItems.length === 0) {
    return null;
  }

  const orderedPendingItems = orderPendingItemsForPosition(dedupedItems, insertionPosition);
  const plan = planCustomOrderInsertion({
    existingItems,
    pendingItems: orderedPendingItems,
    insertionPosition,
    referenceItemId,
  });

  return planAsCustomOrderInsertion(plan, orderedPendingItems);
}

function orderPendingItemsForPosition(
  items: PendingWatchlistItem[],
  insertionPosition: InsertionPosition,
): OrderedPendingWatchlistItem[] {
  const ordered = orderPendingItemsByReleaseDate(items);
  // Old OrderSplice inserted each beginning row at index 0, which reversed release order.
  return insertionPosition === "beginning" ? [...ordered].reverse() : ordered;
}

export function orderPendingItemsByReleaseDate<T extends HasReleaseDate>(
  items: T[],
): Array<T & { pendingIndex: number }> {
  return items
    .map((item, pendingIndex) => ({ ...item, pendingIndex }))
    .sort((left, right) =>
      compareReleaseDates(
        { id: left.pendingIndex, releaseDate: left.releaseDate ?? null },
        { id: right.pendingIndex, releaseDate: right.releaseDate ?? null },
      ),
    );
}

function planAsCustomOrderInsertion(
  plan: CustomOrderWrites | CustomOrderPlanFailure,
  pendingItems: OrderedPendingWatchlistItem[],
): CustomOrderInsertion {
  if (isPlanFailure(plan)) {
    return {
      failure: {
        success: false,
        code: plan.code,
        message: plan.message,
      },
    };
  }
  return { inserts: plan.inserts, updates: plan.updates, pendingItems };
}

function isPlanFailure(
  plan: CustomOrderWrites | CustomOrderPlanFailure,
): plan is CustomOrderPlanFailure {
  return "success" in plan;
}

function dedupePendingItems(
  items: PendingWatchlistItem[],
  existingItems: PersistedWatchlistItem[],
): typeof items {
  const existingKeys = new Set(existingItems.map(toWatchlistItemKey));
  const pendingKeys = new Set<string>();

  return items.filter((item) => {
    const itemKey = toWatchlistItemKey(item);
    if (existingKeys.has(itemKey) || pendingKeys.has(itemKey)) {
      return false;
    }

    pendingKeys.add(itemKey);
    return true;
  });
}
