import type { AddToWatchlistInput, GenericMedia } from "./Mutation";
import { getDeprecatedWatchlistAddRejection } from "@/shared/media/UnifiedMedia";
import { rejectAdd, type WatchlistWriteResult } from "./AdditionOutcome";
import { prevalidateAdditionDestination } from "./AdditionDestination.server";
import { addTVShowToWatchlist } from "./AddTv.server";
import { addMovieToWatchlist } from "./AddMovie.server";
import { addComicToWatchlist } from "./AddComic.server";
import { addBookToWatchlist } from "./AddBook.server";
import { addGameToWatchlist } from "./AddGame.server";
import { addGenericItemToWatchlist } from "./AddGeneric.server";

export const UNSUPPORTED_TV_SOURCE_MESSAGE =
  "TV shows must come from TMDB so Janus can expand them into episodes.";

type SourceMediaAddition = {
  source: AddToWatchlistInput["media"]["source"];
  mediaType: AddToWatchlistInput["media"]["mediaType"];
  add: (input: AddToWatchlistInput) => Promise<WatchlistWriteResult>;
};

const SOURCE_MEDIA_ADDITIONS: readonly SourceMediaAddition[] = [
  {
    source: "tmdb",
    mediaType: "tv",
    add: ({ watchlistId, media, insertionPosition, referenceItemId }) =>
      addTVShowToWatchlist(
        watchlistId,
        Number.parseInt(media.id, 10),
        media,
        insertionPosition,
        referenceItemId,
      ),
  },
  {
    source: "tmdb",
    mediaType: "movie",
    add: ({ watchlistId, media, insertionPosition, referenceItemId }) =>
      addMovieToWatchlist(
        watchlistId,
        Number.parseInt(media.id, 10),
        insertionPosition,
        referenceItemId,
      ),
  },
  {
    source: "comicvine",
    mediaType: "comic",
    add: ({ watchlistId, media, insertionPosition, referenceItemId }) =>
      addComicToWatchlist(watchlistId, media.id, media, insertionPosition, referenceItemId),
  },
  {
    source: "google_books",
    mediaType: "book",
    add: ({ watchlistId, media, insertionPosition, referenceItemId }) =>
      addBookToWatchlist(watchlistId, media, insertionPosition, referenceItemId),
  },
  {
    source: "rawg",
    mediaType: "game",
    add: ({ watchlistId, media, insertionPosition, referenceItemId }) =>
      addGameToWatchlist(watchlistId, media, insertionPosition, referenceItemId),
  },
];

export async function addToWatchlistMutation({
  watchlistId,
  media,
  insertionPosition,
  referenceItemId,
}: AddToWatchlistInput): Promise<WatchlistWriteResult> {
  const deprecatedRejection = getDeprecatedWatchlistAddRejection(media.mediaType);
  if (deprecatedRejection) {
    return rejectAdd(deprecatedRejection.message, "unsupported");
  }

  const destinationFailure = prevalidateAdditionDestination(watchlistId, insertionPosition);
  if (destinationFailure) {
    return destinationFailure;
  }

  if (media.mediaType === "tv" && media.source !== "tmdb") {
    return rejectAdd(UNSUPPORTED_TV_SOURCE_MESSAGE, "unsupported");
  }

  const addition = SOURCE_MEDIA_ADDITIONS.find(
    (candidate) => candidate.source === media.source && candidate.mediaType === media.mediaType,
  );
  if (addition) {
    return addition.add({ watchlistId, media, insertionPosition, referenceItemId });
  }

  return addGenericItemToWatchlist(
    watchlistId,
    media as GenericMedia,
    insertionPosition,
    referenceItemId,
  );
}
