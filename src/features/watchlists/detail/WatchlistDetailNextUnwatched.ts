import type { WatchlistItem } from "@/db/Schema";
import { compareItemsByOrderMode } from "@/features/watchlists/Order";
import type { WatchlistDetailPage } from "./Query";

type WatchlistDetailCounts = {
  totalItems: number;
  watchedItems: number;
};

export function resolveOptimisticNextUnwatched({
  items,
  itemOrderMode,
  previousNextUnwatched,
  counts,
}: {
  items: WatchlistItem[];
  itemOrderMode: WatchlistDetailPage["watchlist"]["itemOrderMode"];
  previousNextUnwatched: WatchlistItem | null;
  counts: WatchlistDetailCounts;
}) {
  return (
    findNextUnwatchedItem(items, itemOrderMode) ??
    nextUnwatchedWhenLoadedPagesAreEmpty(previousNextUnwatched, items.length, counts)
  );
}

function nextUnwatchedWhenLoadedPagesAreEmpty(
  previousNextUnwatched: WatchlistItem | null,
  loadedItemCount: number,
  counts: WatchlistDetailCounts,
) {
  if (counts.watchedItems >= counts.totalItems) {
    return null;
  }

  if (loadedItemCount < counts.totalItems) {
    return previousNextUnwatched;
  }

  return null;
}

function findNextUnwatchedItem(
  items: WatchlistItem[],
  itemOrderMode: WatchlistDetailPage["watchlist"]["itemOrderMode"],
) {
  return items
    .filter((item) => !item.isWatched)
    .reduce<WatchlistItem | null>(
      (nextItem, item) =>
        nextItem && compareItemsByOrderMode(item, nextItem, itemOrderMode) >= 0 ? nextItem : item,
      null,
    );
}
