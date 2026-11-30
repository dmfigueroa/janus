// @vitest-environment jsdom

import type { ReactNode } from "react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@test/utils/Render";
import { afterEach, describe, expect, it, vi } from "vitest";
import { WatchlistsHomeRouteContent } from "@/routes/watchlists.index";
import { WatchNow } from "@/features/lineups/read/WatchNow";
import { nextUnwatchedItem, watchlist } from "@test/features/watchlists/WatchlistFixtures";

vi.mock("@tanstack/react-router", () => ({
  createFileRoute: () => (config: unknown) => ({
    ...(config as object),
    useLoaderData: vi.fn(),
  }),
  useRouter: () => ({ invalidate: vi.fn() }),
  Link: ({
    children,
    params,
    to,
    ...props
  }: {
    children: React.ReactNode;
    params?: { watchlistId?: string; lineupId?: string };
    to: string;
  }) => (
    <a
      href={to
        .replace("$watchlistId", params?.watchlistId ?? "")
        .replace("$lineupId", params?.lineupId ?? "")}
      data-watchlist-id={params?.watchlistId}
      {...props}
    >
      {children}
    </a>
  ),
}));

vi.mock("@tanstack/react-start", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@tanstack/react-start")>()),
  useServerFn: () => vi.fn(),
}));

vi.mock("@/app/Toaster", () => ({ toaster: { create: vi.fn() } }));

type HomeData = Parameters<typeof WatchlistsHomeRouteContent>[0]["initialData"];

function expectCollapsedSection(sectionName: string, listName: string) {
  const trigger = screen.getByRole("button", { name: sectionName });
  expect(trigger.getAttribute("aria-expanded")).toBe("false");
  const content = document.getElementById(trigger.getAttribute("aria-controls") ?? "");
  expect(content?.getAttribute("data-state")).toBe("closed");
  expect(content?.textContent).toContain(listName);
}

function renderPage(ui: ReactNode) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  return render(<QueryClientProvider client={client}>{ui}</QueryClientProvider>);
}

function homeData(overrides?: Partial<HomeData>): HomeData {
  const featuredMovie = watchlist({
    id: 1,
    name: "Movie Night",
    stats: {
      totalItems: 1,
      watchedItems: 0,
      progress: 0,
      nextUnwatched: nextUnwatchedItem(),
      coverImage: null,
      coverMediaType: "movie",
    },
  });
  const backlog = watchlist({ id: 2, name: "Backlog" });

  return {
    totals: {
      watchlists: 2,
      items: 2,
    },
    allWatchlists: [featuredMovie, backlog],
    rotation: [featuredMovie, backlog],
    completed: [],
    paused: [],
    empty: [],
    ...overrides,
  };
}

describe("WatchlistsHomeRouteContent", () => {
  afterEach(() => {
    cleanup();
  });

  it("renders the My Lists administration page without featured sections", () => {
    renderPage(<WatchlistsHomeRouteContent initialData={homeData()} />);

    expect(screen.getByRole("heading", { name: "My Lists" })).not.toBeNull();
    expect(screen.getByText("2 watchlists, 2 items")).not.toBeNull();
    expect(screen.queryByRole("heading", { name: "Up Next by Media" })).toBeNull();
    expect(screen.getByRole("heading", { name: "Watchlists" })).not.toBeNull();
    expect(screen.getByRole("heading", { name: "Movie Night" })).not.toBeNull();
    expect(screen.getByRole("heading", { name: "Backlog" })).not.toBeNull();
    expect(screen.getByText("Next: Next Movie")).not.toBeNull();
    expect(screen.queryByRole("heading", { name: "Next Movie" })).toBeNull();
    expect(screen.queryByText("UP NEXT")).toBeNull();
    expect(screen.queryByRole("button", { name: "Select Movie Night" })).toBeNull();
    expect(screen.getByRole("link", { name: /Movie Night/ }).getAttribute("href")).toBe(
      "/watchlists/1",
    );
    expect(screen.getByRole("link", { name: /Backlog/ }).getAttribute("href")).toBe(
      "/watchlists/2",
    );
    expect(screen.queryByPlaceholderText("Find a list, movie, or show...")).toBeNull();
    expect(screen.queryByRole("button", { name: "Settings" })).toBeNull();
  });

  it("renders completed, empty, and paused lists in collapsed sections below the rotation grid", () => {
    const finished = watchlist({
      id: 3,
      name: "Finished List",
      stats: {
        totalItems: 2,
        watchedItems: 2,
        progress: 100,
        nextUnwatched: null,
        coverImage: null,
        coverMediaType: null,
      },
    });
    const empty = watchlist({ id: 5, name: "Empty List", pausedAt: "2024-06-01 00:00:00" });
    const resting = watchlist({ id: 4, name: "Resting List", pausedAt: "2024-06-01 00:00:00" });

    renderPage(
      <WatchlistsHomeRouteContent
        initialData={homeData({
          allWatchlists: [resting, finished, empty],
          rotation: [],
          completed: [finished],
          paused: [resting],
          empty: [empty],
        })}
      />,
    );

    expectCollapsedSection("Completed (1)", "Finished List");
    expectCollapsedSection("Paused (1)", "Resting List");
    expectCollapsedSection("Empty (1)", "Empty List");
  });

  it("hides featured sections and internal headings in selection mode", () => {
    renderPage(<WatchlistsHomeRouteContent initialData={homeData()} />);

    fireEvent.click(screen.getByRole("button", { name: "Select watchlists to merge" }));

    expect(screen.getByRole("heading", { name: "0 selected" })).not.toBeNull();
    expect(screen.queryByText("2 watchlists, 2 items")).toBeNull();
    expect(screen.queryByRole("heading", { name: "Up Next by Media" })).toBeNull();
    expect(screen.queryByRole("heading", { name: "Watchlists" })).toBeNull();
    expect(screen.queryByText("Create New List")).toBeNull();
    expect(
      screen.getByRole("button", { name: "Select Movie Night" }).getAttribute("aria-pressed"),
    ).toBe("false");
    expect(
      screen.getByRole("button", { name: "Select Backlog" }).getAttribute("aria-pressed"),
    ).toBe("false");
    expect(screen.queryByRole("link", { name: /Movie Night/ })).toBeNull();
  });
});

describe("Watch Now", () => {
  afterEach(cleanup);
  it("hides disabled and empty lineups and links custom lineups with more than six members", () => {
    const lists = Array.from({ length: 7 }, (_, index) =>
      watchlist({
        id: index + 1,
        name: `List ${index + 1}`,
        stats: {
          totalItems: 1,
          watchedItems: 0,
          progress: 0,
          nextUnwatched: nextUnwatchedItem({ title: `Next ${index + 1}` }),
          coverImage: null,
          coverMediaType: "movie",
        },
      }),
    );
    const lineups: Parameters<typeof WatchNow>[0]["lineups"] = [
      {
        id: 7,
        kind: "custom",
        systemKey: null,
        name: "Friends",
        enabled: true,
        rank: 0,
        reference: { kind: "custom", id: 7 },
        configuredWatchlists: lists,
        eligibleWatchlists: lists,
        configuredCount: 7,
        eligibleCount: 7,
      },
      {
        id: 8,
        kind: "custom",
        systemKey: null,
        name: "Hidden",
        enabled: false,
        rank: 1,
        reference: { kind: "custom", id: 8 },
        configuredWatchlists: lists,
        eligibleWatchlists: lists,
        configuredCount: 7,
        eligibleCount: 7,
      },
      {
        id: 9,
        kind: "custom",
        systemKey: null,
        name: "Empty",
        enabled: true,
        rank: 2,
        reference: { kind: "custom", id: 9 },
        configuredWatchlists: [],
        eligibleWatchlists: [],
        configuredCount: 0,
        eligibleCount: 0,
      },
    ];
    renderPage(<WatchNow lineups={lineups} />);
    expect(screen.getByRole("heading", { name: "Watch Now" })).not.toBeNull();
    expect(screen.getByRole("link", { name: "Friends" }).getAttribute("href")).toBe(
      "/rotations/custom/7",
    );
    expect(screen.getByRole("link", { name: "View all" })).not.toBeNull();
    expect(screen.queryByText("Hidden")).toBeNull();
    expect(screen.queryByText("Empty")).toBeNull();
    expect(screen.getByRole("heading", { name: "Next 1" })).not.toBeNull();
    expect(screen.getByRole("heading", { name: "Next 2" })).not.toBeNull();
    expect(screen.getByRole("heading", { name: "Next 3" })).not.toBeNull();
    expect(screen.queryByRole("heading", { name: "Next 4" })).toBeNull();
    expect(screen.queryByText("UP NEXT")).toBeNull();
    expect(screen.getByRole("link", { name: "Next 4" })).not.toBeNull();
    expect(screen.getByRole("link", { name: "Next 6" })).not.toBeNull();
    expect(screen.queryByRole("link", { name: "Next 7" })).toBeNull();
  });
  it("offers recovery links when no lineup is visible", () => {
    renderPage(<WatchNow lineups={[]} />);
    expect(screen.getByRole("link", { name: "Customize" })).not.toBeNull();
    expect(screen.getByRole("link", { name: "View My Lists" })).not.toBeNull();
  });
});
