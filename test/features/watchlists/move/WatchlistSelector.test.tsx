// @vitest-environment jsdom

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { Provider } from "@/app/Provider";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { WatchlistSummary } from "@/features/watchlists/list/Query.server";
import { WatchlistSelector } from "@/features/watchlists/move/WatchlistSelector";
import { watchlist } from "@test/features/watchlists/WatchlistFixtures";

describe("WatchlistSelector", () => {
  afterEach(() => {
    cleanup();
  });

  const watchlists: WatchlistSummary[] = [
    watchlist({ id: 1, name: "Movie Night" }),
    watchlist({ id: 2, name: "TV Shows" }),
    watchlist({ id: 3, name: "Anime Collection" }),
  ];

  it("renders all watchlists when no search query is entered", () => {
    renderWithProvider(
      <WatchlistSelector
        watchlists={watchlists}
        selectedId={null}
        isLoading={false}
        isError={false}
        onSelect={() => {}}
      />,
    );

    expect(screen.getByText("Movie Night")).not.toBeNull();
    expect(screen.getByText("TV Shows")).not.toBeNull();
    expect(screen.getByText("Anime Collection")).not.toBeNull();
  });

  it("filters watchlists by name when a search query is typed", () => {
    renderWithProvider(
      <WatchlistSelector
        watchlists={watchlists}
        selectedId={null}
        isLoading={false}
        isError={false}
        onSelect={() => {}}
      />,
    );

    const searchInput = screen.getByPlaceholderText("Search watchlists...");
    fireEvent.change(searchInput, { target: { value: "movie" } });

    expect(screen.getByText("Movie Night")).not.toBeNull();
    expect(screen.queryByText("TV Shows")).toBeNull();
    expect(screen.queryByText("Anime Collection")).toBeNull();
  });

  it("shows a message when the search query matches no watchlists", () => {
    renderWithProvider(
      <WatchlistSelector
        watchlists={watchlists}
        selectedId={null}
        isLoading={false}
        isError={false}
        onSelect={() => {}}
      />,
    );

    const searchInput = screen.getByPlaceholderText("Search watchlists...");
    fireEvent.change(searchInput, { target: { value: "nonexistent" } });

    expect(screen.getByText("No matching watchlists")).not.toBeNull();
    expect(screen.queryByText("Movie Night")).toBeNull();
  });

  it("restores the full list when the search query is cleared", () => {
    renderWithProvider(
      <WatchlistSelector
        watchlists={watchlists}
        selectedId={null}
        isLoading={false}
        isError={false}
        onSelect={() => {}}
      />,
    );

    const searchInput = screen.getByPlaceholderText("Search watchlists...");
    fireEvent.change(searchInput, { target: { value: "tv" } });
    expect(screen.getByText("TV Shows")).not.toBeNull();
    expect(screen.queryByText("Movie Night")).toBeNull();

    fireEvent.change(searchInput, { target: { value: "" } });
    expect(screen.getByText("Movie Night")).not.toBeNull();
    expect(screen.getByText("TV Shows")).not.toBeNull();
    expect(screen.getByText("Anime Collection")).not.toBeNull();
  });

  it("prevents Enter key from triggering form submission", () => {
    renderWithProvider(
      <WatchlistSelector
        watchlists={watchlists}
        selectedId={null}
        isLoading={false}
        isError={false}
        onSelect={() => {}}
      />,
    );

    const searchInput = screen.getByPlaceholderText("Search watchlists...") as HTMLInputElement;
    const keyDownEvent = new KeyboardEvent("keydown", {
      key: "Enter",
      bubbles: true,
      cancelable: true,
    });
    const preventDefaultSpy = vi.spyOn(keyDownEvent, "preventDefault");
    searchInput.dispatchEvent(keyDownEvent);

    expect(preventDefaultSpy).toHaveBeenCalled();
  });

  it("preserves the selected watchlist even when hidden by search", () => {
    const onSelect = vi.fn();
    renderWithProvider(
      <WatchlistSelector
        watchlists={watchlists}
        selectedId={2}
        isLoading={false}
        isError={false}
        onSelect={onSelect}
      />,
    );

    const searchInput = screen.getByPlaceholderText("Search watchlists...");
    fireEvent.change(searchInput, { target: { value: "anime" } });

    expect(screen.queryByText("TV Shows")).toBeNull();
    expect(screen.getByText("Anime Collection")).not.toBeNull();
  });
});

function renderWithProvider(children: ReactNode) {
  return render(<Provider>{children}</Provider>);
}
