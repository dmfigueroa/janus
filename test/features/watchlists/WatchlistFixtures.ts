import type { WatchlistItem } from "@/db/Schema";
import type { WatchlistDetailPage } from "@/features/watchlists/detail/Query";
import type { WatchlistSummary } from "@/features/watchlists/list/Query";

const addedAt = "2024-01-01 00:00:00";

const blankItem = {
  watchlistId: 1,
  source: "tmdb",
  mediaType: "movie",
  parentId: null,
  parentTitle: null,
  season: null,
  episode: null,
  posterPath: null,
  releaseDate: null,
  voteAverage: null,
  runtime: null,
  customRank: null,
  isWatched: false,
  authors: null,
  addedAt,
} satisfies Omit<WatchlistItem, "id" | "title" | "tmdbId">;

const blankWatchlist = {
  description: null,
  itemOrderMode: "release",
  createdAt: addedAt,
  updatedAt: null,
  lastWatchedAt: null,
  lastItemAddedAt: null,
  pausedAt: null,
} satisfies Omit<WatchlistSummary, "id" | "name" | "stats">;

const detailPageDefaults = {
  id: 1,
  name: "Watchlist",
  itemOrderMode: "release",
  pausedAt: null,
  watchedItems: 0,
} satisfies {
  id: number;
  name: string;
  itemOrderMode: WatchlistSummary["itemOrderMode"];
  pausedAt: string | null;
  watchedItems: number;
};

export function watchlistItem(
  overrides: Partial<WatchlistItem> & Pick<WatchlistItem, "id" | "title">,
): WatchlistItem {
  return {
    ...blankItem,
    ...overrides,
    tmdbId: overrides.tmdbId ?? String(overrides.id),
  };
}

export function nextUnwatchedItem(overrides: Partial<WatchlistItem> = {}): WatchlistItem {
  return watchlistItem({
    id: 10,
    title: "Next Movie",
    tmdbId: "movie-10",
    releaseDate: "2024-01-01",
    ...overrides,
  });
}

function watchlistStats(
  overrides: Partial<WatchlistSummary["stats"]> = {},
): WatchlistSummary["stats"] {
  return {
    totalItems: 1,
    watchedItems: 0,
    progress: 0,
    nextUnwatched: null,
    coverImage: null,
    coverMediaType: null,
    ...overrides,
  };
}

export function activeWatchlistStats(
  watchlistId: number,
  nextItem: Partial<WatchlistItem> = {},
): WatchlistSummary["stats"] {
  const nextUnwatched = nextUnwatchedItem({ watchlistId, ...nextItem });
  return watchlistStats({
    nextUnwatched,
    coverMediaType: nextUnwatched.mediaType,
  });
}

export function watchlist(
  overrides: Partial<WatchlistSummary> & Pick<WatchlistSummary, "id" | "name">,
): WatchlistSummary {
  return {
    ...blankWatchlist,
    ...overrides,
    stats: overrides.stats ?? watchlistStats(),
  };
}

export function watchlistDetailPage(page: {
  items: WatchlistItem[];
  id?: number;
  name?: string;
  itemOrderMode?: WatchlistSummary["itemOrderMode"];
  pausedAt?: string | null;
  totalItems?: number;
  watchedItems?: number;
}): WatchlistDetailPage {
  const fields = { ...detailPageDefaults, ...page };
  const totalItems = fields.totalItems ?? fields.items.length;

  return {
    watchlist: watchlist({
      id: fields.id,
      name: fields.name,
      itemOrderMode: fields.itemOrderMode,
      pausedAt: fields.pausedAt,
      stats: watchlistStats({
        totalItems,
        watchedItems: fields.watchedItems,
        progress: progressPercent(fields.watchedItems, totalItems),
      }),
    }),
    items: fields.items,
  };
}

function progressPercent(watchedItems: number, totalItems: number) {
  if (!totalItems) return 0;
  return Math.round((watchedItems / totalItems) * 100);
}
