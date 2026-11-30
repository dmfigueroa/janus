import { readWatchlistLifecycle } from "../lifecycle/WatchlistLifecycle";
import { createServerFn } from "@tanstack/react-start";
import type { WatchlistSummary } from "@/features/watchlists/list/Query";

function buildWatchlistHomeTotals(watchlists: WatchlistSummary[]) {
  return {
    watchlists: watchlists.length,
    items: watchlists.reduce((total, watchlist) => total + watchlist.stats.totalItems, 0),
  };
}

function partitionWatchlistHomeSections(allWatchlists: WatchlistSummary[]) {
  return {
    rotation: allWatchlists.filter(
      (watchlist) => readWatchlistLifecycle(watchlist).section === "rotation",
    ),
    completed: allWatchlists.filter(
      (watchlist) => readWatchlistLifecycle(watchlist).section === "completed",
    ),
    paused: allWatchlists.filter(
      (watchlist) => readWatchlistLifecycle(watchlist).section === "paused",
    ),
    empty: allWatchlists.filter(
      (watchlist) => readWatchlistLifecycle(watchlist).section === "empty",
    ),
  };
}

export function buildWatchlistHome(allWatchlists: WatchlistSummary[]) {
  const sections = partitionWatchlistHomeSections(allWatchlists);
  const totals = buildWatchlistHomeTotals(allWatchlists);

  return { totals, allWatchlists, ...sections };
}

export type WatchlistHomeData = ReturnType<typeof buildWatchlistHome>;

export const getWatchlistHomeData = createServerFn().handler(async () => {
  const { setResponseHeader } = await import("@tanstack/react-start/server");
  const { listWatchlistSummaries } = await import("@/features/watchlists/list/Query.server");
  setResponseHeader("cache-control", "private, no-cache");
  const allWatchlists = await listWatchlistSummaries({ orderBy: "recency" });
  return buildWatchlistHome(allWatchlists);
});
