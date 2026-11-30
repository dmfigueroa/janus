import type { DatabaseTransaction } from "@/db/Db.server";
import { watchlistItems, watchlists } from "@/db/Schema";
import { and, eq, inArray } from "drizzle-orm";
import type { InsertionPosition } from "@/features/watchlists/Order";
import { MoveItemError } from "@/features/watchlists/Errors.server";
import {
  customInsertionFailure,
  isAnchorPosition,
  sameListAnchorFailure,
} from "./MovementSelection.server";
import type { MoveDestination } from "./MoveWatchlistItems.server";

type WatchlistItemRow = typeof watchlistItems.$inferSelect;

type MoveInput = {
  destinationWatchlistId: number;
  position?: InsertionPosition;
  referenceItemId?: number;
};

export function assertMoveAllowed(
  transaction: DatabaseTransaction,
  items: WatchlistItemRow[],
  destination: MoveDestination,
  input: MoveInput,
  rejectSameListAnchor: boolean,
): MoveDestination {
  const resolvedDestination = readDestinationOrThrow(transaction, destination.id);
  if (rejectSameListAnchor) {
    assertNotSameListAnchor(items[0]!, resolvedDestination, input.position);
  }
  throwIfInsertionFailure(resolvedDestination, input);
  assertNoDuplicates(transaction, items, resolvedDestination.id);
  return resolvedDestination;
}

function throwIfInsertionFailure(destination: MoveDestination, input: MoveInput) {
  const insertionFailure = customInsertionFailure(
    destination.itemOrderMode,
    input.position,
    input.referenceItemId,
  );
  if (insertionFailure) {
    throw new MoveItemError(insertionFailure.message, insertionFailure.code);
  }
}

function assertNotSameListAnchor(
  item: WatchlistItemRow,
  destination: MoveDestination,
  position: InsertionPosition | undefined,
) {
  if (isAnchorPosition(position) && item.watchlistId === destination.id) {
    const failure = sameListAnchorFailure();
    throw new MoveItemError(failure.message, failure.code);
  }
}

function readDestinationOrThrow(
  transaction: DatabaseTransaction,
  destinationWatchlistId: number,
): MoveDestination {
  const watchlist = transaction
    .select({
      id: watchlists.id,
      name: watchlists.name,
      itemOrderMode: watchlists.itemOrderMode,
    })
    .from(watchlists)
    .where(eq(watchlists.id, destinationWatchlistId))
    .get();
  if (!watchlist) {
    throw new MoveItemError("Destination watchlist not found.", "not_found");
  }
  return watchlist;
}

function assertNoDuplicates(
  transaction: DatabaseTransaction,
  items: WatchlistItemRow[],
  destinationWatchlistId: number,
) {
  if (items.length === 0) {
    return;
  }
  const candidates = transaction
    .select({
      tmdbId: watchlistItems.tmdbId,
      mediaType: watchlistItems.mediaType,
    })
    .from(watchlistItems)
    .where(
      and(
        eq(watchlistItems.watchlistId, destinationWatchlistId),
        inArray(
          watchlistItems.tmdbId,
          items.map((item) => item.tmdbId),
        ),
      ),
    )
    .all();

  throwIfDuplicateCandidate(items, candidates);
}

function throwIfDuplicateCandidate(
  items: WatchlistItemRow[],
  candidates: Array<{ tmdbId: string; mediaType: string }>,
) {
  const duplicate = items.find((item) => hasDuplicateCandidate(item, candidates));
  if (duplicate) {
    throw new MoveItemError("Item already exists in the destination watchlist.", "duplicate");
  }
}

function hasDuplicateCandidate(
  item: WatchlistItemRow,
  candidates: Array<{ tmdbId: string; mediaType: string }>,
) {
  return candidates.some(
    (candidate) => candidate.tmdbId === item.tmdbId && candidate.mediaType === item.mediaType,
  );
}
