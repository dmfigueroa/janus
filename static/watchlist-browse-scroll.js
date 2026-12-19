import { createPageController } from "@janus/page-events";

const { signal } = createPageController();
let pendingRestore = null;

function findVisibleCard(grid) {
  if (!grid) return null;
  const viewportHeight = window.innerHeight;
  for (const card of grid.querySelectorAll(".watchlist-card[data-watchlist-id]")) {
    const { top, bottom } = card.getBoundingClientRect();
    if (bottom > 0 && top < viewportHeight) return { id: card.id, top };
  }
  return null;
}

function openSectionIds(browse) {
  return [...browse.querySelectorAll("details.watchlist-section[open]")].map(
    (section) => section.id,
  );
}

function captureBrowseState({ detail }) {
  if (!detail || detail.shouldSwap === false) return;
  const { elt, target } = detail;
  if (target?.id !== "watchlist-browse") return;
  if (elt?.id === "watchlist-search") {
    pendingRestore = null;
    return;
  }
  pendingRestore = {
    scrollY: window.scrollY,
    anchor: findVisibleCard(target.querySelector("#watchlist-grid")),
    openSections: openSectionIds(target),
  };
}

function anchorDelta(anchor) {
  const nextAnchor = anchor ? document.getElementById(anchor.id) : null;
  if (!nextAnchor) return null;
  const delta = nextAnchor.getBoundingClientRect().top - anchor.top;
  return Math.abs(delta) < window.innerHeight ? delta : null;
}

function restoreScroll({ scrollY, anchor }) {
  const delta = anchorDelta(anchor);
  if (delta !== null) {
    if (Math.abs(delta) > 1) window.scrollBy(0, delta);
    return;
  }
  window.scrollTo(0, scrollY);
}

function restoreScrollAfterSwap() {
  if (!pendingRestore || !document.getElementById("watchlist-browse")) return;
  restoreScroll(pendingRestore);
}

function restoreSectionsAfterSettle() {
  if (!pendingRestore || !document.getElementById("watchlist-browse")) return;
  const state = pendingRestore;
  pendingRestore = null;
  for (const id of state.openSections) {
    const section = document.getElementById(id);
    if (section instanceof HTMLDetailsElement) section.open = true;
  }
  if (state.openSections.length > 0) restoreScroll(state);
}

document.addEventListener("htmx:beforeSwap", captureBrowseState, { signal });
document.addEventListener("htmx:afterSwap", restoreScrollAfterSwap, { signal });
document.addEventListener("htmx:afterSettle", restoreSectionsAfterSettle, { signal });
