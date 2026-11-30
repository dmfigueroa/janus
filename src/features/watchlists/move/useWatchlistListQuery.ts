import { useQuery } from "@tanstack/react-query";
import { useServerFn } from "@tanstack/react-start";
import { getWatchlistList, watchlistListQueryKey } from "@/features/watchlists/list/Query";
import type { WatchlistSummary } from "@/features/watchlists/list/Query.server";

export function useWatchlistListQuery({ enabled }: { enabled: boolean }) {
  const watchlistListFn = useServerFn(getWatchlistList);
  return useQuery<WatchlistSummary[], Error>({
    queryKey: watchlistListQueryKey(),
    queryFn: () => watchlistListFn({ data: {} }),
    staleTime: Infinity,
    enabled,
  });
}
