// @vitest-environment jsdom

import { Suspense } from "react";
import { cleanup, fireEvent, render, screen, waitFor } from "@test/utils/Render";
import { QueryClient, QueryClientProvider, dehydrate, hydrate } from "@tanstack/react-query";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  getWatchlistDetailPage,
  watchlistDetailInfiniteQueryOptions,
  watchlistDetailQueryKey,
} from "@/features/watchlists/detail/Query";
import {
  deleteWatchlist,
  pauseWatchlist,
  resumeWatchlist,
} from "@/features/watchlists/lifecycle/WatchlistLifecycleActions";
import { reorderWatchlistItems } from "@/features/watchlists/reorder/Mutation";
import { WatchlistDetailScreen } from "@/features/watchlists/detail/WatchlistDetailScreen";
import { watchlistDetailPage, watchlistItem } from "@test/features/watchlists/WatchlistFixtures";

const mocks = vi.hoisted(() => ({
  read: vi.fn(),
  save: vi.fn(),
  pause: vi.fn(),
  resume: vi.fn(),
  deleteWatchlist: vi.fn(),
  navigate: vi.fn(),
  routerInvalidate: vi.fn(),
  toast: vi.fn(),
}));

vi.mock("@tanstack/react-start", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@tanstack/react-start")>()),
  useServerFn: (serverFunction: unknown) => {
    if (serverFunction === getWatchlistDetailPage) return mocks.read;
    if (serverFunction === pauseWatchlist) return mocks.pause;
    if (serverFunction === resumeWatchlist) return mocks.resume;
    if (serverFunction === deleteWatchlist) return mocks.deleteWatchlist;
    if (serverFunction === reorderWatchlistItems) return mocks.save;
    return async () => ({ success: true });
  },
}));
vi.mock("@tanstack/react-router", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@tanstack/react-router")>()),
  useNavigate: () => mocks.navigate,
  useRouter: () => ({ invalidate: mocks.routerInvalidate }),
}));
vi.mock("@/app/Toaster", () => ({ toaster: { create: mocks.toast } }));

let rowGeometry: { mockRestore: () => void } | undefined;

afterEach(() => {
  rowGeometry?.mockRestore();
  rowGeometry = undefined;
  cleanup();
  vi.clearAllMocks();
});

beforeEach(() => {
  window.scrollTo = vi.fn();
  mocks.pause.mockResolvedValue({ success: true });
  mocks.resume.mockResolvedValue({ success: true });
  mocks.deleteWatchlist.mockResolvedValue({ success: true });
  mocks.routerInvalidate.mockResolvedValue(undefined);
  mocks.navigate.mockResolvedValue(undefined);
});

describe("detail lifecycle actions", () => {
  it("pauses from the header and refreshes watchlist and lineup caches", async () => {
    const client = await renderLoadedScreen();
    const invalidateQueries = vi.spyOn(client, "invalidateQueries");

    await chooseWatchlistAction("Pause watchlist");

    await waitFor(() => expect(mocks.pause).toHaveBeenCalledWith({ data: { watchlistId: 1 } }));
    expect(mocks.resume).not.toHaveBeenCalled();
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: ["watchlists"] });
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: ["lineups"] });
    expect(mocks.routerInvalidate).toHaveBeenCalled();
    client.clear();
  });

  it("resumes from the header and refreshes watchlist and lineup caches", async () => {
    const client = await renderLoadedScreen({ pausedAt: "2024-06-01 00:00:00" });
    const invalidateQueries = vi.spyOn(client, "invalidateQueries");

    expect(screen.getByText("Paused").getAttribute("role")).toBe("status");
    await chooseWatchlistAction("Resume watchlist");

    await waitFor(() => expect(mocks.resume).toHaveBeenCalledWith({ data: { watchlistId: 1 } }));
    expect(mocks.pause).not.toHaveBeenCalled();
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: ["watchlists"] });
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: ["lineups"] });
    expect(mocks.routerInvalidate).toHaveBeenCalled();
    client.clear();
  });

  it("deletes from the detail screen, confirms, and returns home", async () => {
    const client = await renderLoadedScreen();
    const invalidateQueries = vi.spyOn(client, "invalidateQueries");

    await chooseWatchlistAction("Delete watchlist");
    const name = await screen.findByRole("textbox", { name: /watchlist name/i });
    expect(
      (screen.getByRole("button", { name: "Delete watchlist" }) as HTMLButtonElement).disabled,
    ).toBe(true);
    fireEvent.change(name, { target: { value: "Watchlist" } });
    fireEvent.click(screen.getByRole("button", { name: "Delete watchlist" }));

    await waitFor(() => expect(mocks.deleteWatchlist).toHaveBeenCalledWith({ data: { id: 1 } }));
    await waitFor(() => expect(mocks.navigate).toHaveBeenCalledWith({ to: "/", replace: true }));
    expect(mocks.toast).toHaveBeenCalledWith({ type: "success", title: "Watchlist deleted" });
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: ["watchlists"] });
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: ["lineups"] });
    expect(mocks.routerInvalidate).toHaveBeenCalled();
    client.clear();
  });
});

describe("SSR hydration and canonical detail query", () => {
  it("hydrates loader-primed detail data without an empty flash or duplicate page-1 request", async () => {
    const pageOne = watchlistDetailPage({
      itemOrderMode: "custom",
      items: [
        watchlistItem({ id: 1, title: "First", customRank: 1 }),
        watchlistItem({ id: 2, title: "Second", customRank: 2 }),
      ],
    });
    const serverClient = new QueryClient();
    const serverFetch = vi.fn().mockResolvedValue(pageOne);
    await serverClient.ensureInfiniteQueryData(
      watchlistDetailInfiniteQueryOptions({ watchlistId: 1, unwatchedOnly: false }, serverFetch),
    );

    const client = new QueryClient();
    hydrate(client, dehydrate(serverClient));

    renderScreen(1, client);

    expect(screen.queryByText("Loading watchlist")).toBeNull();
    expect(itemTitles()).toEqual(["First", "Second"]);
    expect(serverFetch).toHaveBeenCalledTimes(1);
    expect(serverFetch).toHaveBeenCalledWith({
      data: { watchlistId: 1, pageSize: 50, unwatchedOnly: false, cursor: 1 },
    });
    expect(mocks.read).not.toHaveBeenCalled();
    client.clear();
  });

  it("forwards normalized pageSize through useServerFn when loading unprimed filters", async () => {
    const client = await renderLoadedScreen();

    expect(mocks.read).toHaveBeenCalledWith({
      data: { watchlistId: 1, pageSize: 50, query: undefined, unwatchedOnly: false, cursor: 1 },
    });
    client.clear();
  });
});

describe("custom timeline optimistic query identity", () => {
  it.each(["initial", "search", "all items"])(
    "updates the rendered cache before save completes: %s",
    async (filter) => {
      const client = await renderCustomTimeline(filter);

      await dragFirstAfterSecond();

      await waitFor(() => expect(itemTitles()).toEqual(["Second", "First"]));
      expect(screen.queryByRole("button", { name: "Move First" })).toBeNull();
      expect(
        (screen.getByRole("searchbox", { name: "Search titles" }) as HTMLInputElement).disabled,
      ).toBe(true);
      expect(mocks.save).toHaveBeenCalledOnce();
      expect(mocks.save).toHaveBeenCalledWith({
        data: {
          watchlistId: 1,
          movedItemId: 1,
          referenceItemId: 2,
          position: "after",
        },
      });
      client.clear();
    },
  );
});

function createQueryClient() {
  return new QueryClient({
    defaultOptions: {
      queries: { retry: false, staleTime: Infinity },
      mutations: { retry: false },
    },
  });
}

function renderScreen(watchlistId: number, client: QueryClient) {
  render(
    <QueryClientProvider client={client}>
      <Suspense fallback={<div>Loading watchlist</div>}>
        <WatchlistDetailScreen watchlistId={watchlistId} />
      </Suspense>
    </QueryClientProvider>,
  );
}

async function renderLoadedScreen(page?: { pausedAt?: string | null }) {
  const initialData = watchlistDetailPage({
    pausedAt: page?.pausedAt ?? null,
    items: [watchlistItem({ id: 1, title: "First" })],
  });
  const client = createQueryClient();
  mocks.read.mockResolvedValue(initialData);
  renderScreen(1, client);
  await waitFor(() => expect(itemTitles()).toEqual(["First"]));
  return client;
}

async function renderCustomTimeline(filter: string) {
  const initialData = watchlistDetailPage({
    itemOrderMode: "custom",
    items: [
      watchlistItem({ id: 1, title: "First", customRank: 1 }),
      watchlistItem({ id: 2, title: "Second", customRank: 2 }),
    ],
  });
  const client = createQueryClient();
  client.setQueryData(watchlistDetailQueryKey({ watchlistId: 1, unwatchedOnly: false }), {
    pages: [initialData],
    pageParams: [1],
  });
  mocks.read.mockResolvedValue(initialData);
  mocks.save.mockReturnValue(new Promise(() => {}));
  renderScreen(1, client);
  await waitFor(() => expect(itemTitles()).toEqual(["First", "Second"]));
  if (filter === "search") {
    fireEvent.change(screen.getByRole("searchbox", { name: "Search titles" }), {
      target: { value: "match" },
    });
    await waitFor(() =>
      expect(mocks.read).toHaveBeenCalledWith({
        data: expect.objectContaining({ query: "match" }),
      }),
    );
    await waitFor(() => expect(itemTitles()).toEqual(["First", "Second"]));
  }
  if (filter === "all items") {
    fireEvent.click(screen.getByRole("button", { name: "All" }));
    expect(screen.getByRole("button", { name: "All" }).getAttribute("aria-pressed")).toBe("true");
  }
  return client;
}

function itemTitles() {
  return screen.getAllByRole("heading", { level: 3 }).map((heading) => heading.textContent);
}

async function chooseWatchlistAction(name: string) {
  fireEvent.click(screen.getByRole("button", { name: "Watchlist actions" }));
  fireEvent.click(await screen.findByRole("menuitem", { name }));
}

async function dragFirstAfterSecond() {
  rowGeometry = vi
    .spyOn(HTMLElement.prototype, "getBoundingClientRect")
    .mockImplementation(function (this: HTMLElement) {
      const row = this.closest("[data-testid^='watchlist-timeline-row-']");
      const rows = Array.from(
        document.querySelectorAll("[data-testid^='watchlist-timeline-row-']"),
      );
      const top = row ? 100 + rows.indexOf(row) * 100 : 100;
      return {
        x: 0,
        y: top,
        top,
        left: 0,
        bottom: top + 90,
        right: 300,
        width: 300,
        height: 90,
        toJSON() {
          return {};
        },
      } as DOMRect;
    });
  const handle = screen.getByRole("button", { name: "Move First" });
  fireEvent.mouseDown(handle, { button: 0, clientX: 16, clientY: 140 });
  await waitFor(() => expect(screen.getAllByRole("heading", { name: "First" })).toHaveLength(2));
  fireEvent.mouseMove(document, { clientX: 16, clientY: 240 });
  fireEvent.mouseUp(document, { clientX: 16, clientY: 240 });
}
