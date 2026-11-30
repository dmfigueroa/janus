import { providerAdditionFailure } from "./ProviderAdditionFailure.server";
import type { WatchlistMedia } from "./Mutation";
import { getGameDetails } from "@/server/providers/Rawg.server";
import type { AddToWatchlistInsertionPosition } from "./Mutation";
import { type WatchlistWriteResult } from "./AdditionOutcome";
import { addGenericItemToWatchlist } from "./AddGeneric.server";

export async function addGameToWatchlist(
  watchlistId: number,
  media: WatchlistMedia,
  insertionPosition?: AddToWatchlistInsertionPosition,
  referenceItemId?: number,
): Promise<WatchlistWriteResult> {
  let details: Awaited<ReturnType<typeof getGameDetails>>;
  try {
    details = await getGameDetails(media.id);
  } catch (error) {
    return providerAdditionFailure(error, "RAWG");
  }
  return addGenericItemToWatchlist(watchlistId, details, insertionPosition, referenceItemId);
}
