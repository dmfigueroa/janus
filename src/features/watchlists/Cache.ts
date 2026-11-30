import type { QueryClient } from "@tanstack/react-query";
import { invalidateLineupQueries } from "@/features/lineups/Cache";

export const watchlistHomeQueryKey = ["watchlists", "home"] as const;

type WatchlistCacheRouter = {
  invalidate: () => Promise<unknown>;
};

export function invalidateWatchlistQueries(queryClient: QueryClient) {
  return Promise.all([
    queryClient.invalidateQueries({ queryKey: ["watchlists"] }),
    invalidateLineupQueries(queryClient),
  ]);
}

export async function synchronizeWatchlistCaches(
  queryClient: QueryClient,
  router: WatchlistCacheRouter,
) {
  await invalidateWatchlistQueries(queryClient);
  await router.invalidate();
}

export function watchlistMutationErrorTitle(error: unknown, fallback: string) {
  if (error instanceof Error && error.message.trim() !== "") {
    return error.message;
  }

  return fallback;
}
