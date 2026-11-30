import type { AddToWatchlistInsertionPosition } from "./Mutation";
import { validateDestinationOrderMode } from "@/features/watchlists/InsertionAnchor";
import { getWatchlistById } from "@/features/watchlists/Repository.server";

export type DestinationValidationFailure = {
  success: false;
  code: "not_found" | "insertion_choice_required" | "not_custom_mode";
  message: string;
  affectedCount: 0;
};

export function prevalidateAdditionDestination(
  watchlistId: number,
  insertionPosition?: AddToWatchlistInsertionPosition,
): DestinationValidationFailure | null {
  return validateAdditionDestination({
    watchlist: getWatchlistById(watchlistId),
    insertionPosition,
  });
}

export function validateAdditionDestination({
  watchlist,
  insertionPosition,
}: {
  watchlist: { itemOrderMode: "release" | "custom" } | null;
  insertionPosition?: AddToWatchlistInsertionPosition;
}): DestinationValidationFailure | null {
  if (!watchlist) {
    return watchlistNotFoundFailure();
  }
  const orderModeFailure = validateDestinationOrderMode(watchlist.itemOrderMode, insertionPosition);
  if (!orderModeFailure) {
    return null;
  }
  return {
    success: false,
    code: orderModeFailure.code,
    message: orderModeFailure.message,
    affectedCount: 0,
  };
}

function watchlistNotFoundFailure(): DestinationValidationFailure {
  return {
    success: false,
    code: "not_found",
    message: "Watchlist not found.",
    affectedCount: 0,
  };
}
