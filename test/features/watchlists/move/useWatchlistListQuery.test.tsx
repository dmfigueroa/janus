// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { describe, expect, it, vi } from "vitest";
import { watchlistListQueryKey } from "@/features/watchlists/list/Query";
import { useWatchlistListQuery } from "@/features/watchlists/move/useWatchlistListQuery";

vi.mock("@tanstack/react-start", () => ({
  useServerFn: () => vi.fn().mockResolvedValue([]),
  createServerFn: () => ({
    validator: () => ({
      handler: () => vi.fn(),
    }),
  }),
}));

describe("useWatchlistListQuery", () => {
  it("reads and writes through watchlistListQueryKey so invalidation shares one list cache", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    function Wrapper({ children }: { children: ReactNode }) {
      return <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>;
    }

    renderHook(() => useWatchlistListQuery({ enabled: true }), { wrapper: Wrapper });

    await waitFor(() => {
      expect(
        queryClient.getQueryCache().findAll({ queryKey: watchlistListQueryKey(), exact: true }),
      ).toHaveLength(1);
    });

    const [listQuery] = queryClient
      .getQueryCache()
      .findAll({ queryKey: ["watchlists", "list"], exact: false });
    expect(listQuery?.queryKey).toEqual(watchlistListQueryKey());
  });
});
