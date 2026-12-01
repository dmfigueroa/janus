import { getWatchlistById } from "@/features/watchlists/Repository.server";
import type { AddToWatchlistInsertionPosition } from "./Mutation";
import {
  validateAdditionDestination,
  type DestinationValidationFailure,
} from "./AdditionDestination";

export type { DestinationValidationFailure };

export function prevalidateAdditionDestination(
  watchlistId: number,
  insertionPosition?: AddToWatchlistInsertionPosition,
): DestinationValidationFailure | null {
  return validateAdditionDestination({
    watchlist: getWatchlistById(watchlistId),
    insertionPosition,
  });
}
