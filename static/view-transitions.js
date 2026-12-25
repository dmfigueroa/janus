import { createPageController } from "@janus/page-events";

const EMPTY_ROUTE = { kind: "other", path: "", id: null, year: null };
const TABS = new Set(["watch-now", "watchlists", "search"]);
const DRILL_IN_PAIRS = new Set(["watch-now->lineup", "rotations->lineup", "watch-now->wrapped"]);
const DRILL_OUT_PAIRS = new Set([
  "watchlist->watch-now",
  "watchlist->watchlists",
  "watchlist->lineup",
  "watchlist->wrapped",
  "lineup->watch-now",
  "lineup->rotations",
  "wrapped->watch-now",
]);
const STATIC_ROUTES = { "/": "watch-now", "/watchlists": "watchlists", "/search": "search", "/rotations": "rotations" };
const ROUTE_PATTERNS = [
  { regex: /^\/watchlists\/(\d+)$/, make: (path, match) => ({ kind: "watchlist", path, id: match[1], year: null }) },
  {
    regex: /^\/rotations\/custom\/(\d+)$/,
    make: (path, match) => ({ kind: "lineup", path, id: match[1], year: null }),
  },
  {
    regex: /^\/wrapped\/(\d{4})$/,
    make: (path, match) => ({ kind: "wrapped", path, id: null, year: Number(match[1]) }),
  },
];
const prefersReducedMotion = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;
const cardArt = (card) =>
  card?.querySelector(".cover-frame") || card?.querySelector(".card-cover, .watch-now-choice-art, .wrapped-poster-art");
const thumbnailCardForLink = (link) =>
  link?.closest?.(".watchlist-card, .watch-now-choice, .wrapped-poster-tile") || null;

let lastClickedLink = null;
let outgoingSession = null;
let incomingSession = null;
let htmxSession = null;
let htmxKind = null;
let htmxLineupKey = null;

function isVisible(element) {
  if (!(element instanceof Element) || !element.isConnected || element.closest("[hidden]")) return false;
  const rect = element.getBoundingClientRect();
  return rect.width > 0 && rect.height > 0 && rect.bottom > 0 && rect.top < window.innerHeight;
}

function createTagSession() {
  const names = new Set();
  const entries = [];
  const tag = (element, name, kind) => {
    if (!name || names.has(name) || !isVisible(element)) return false;
    names.add(name);
    element.style.viewTransitionName = name;
    if (kind) element.style.viewTransitionClass = kind;
    entries.push(element);
    return true;
  };
  const clear = () => {
    for (const element of entries.splice(0)) {
      element.style.viewTransitionName = "";
      element.style.viewTransitionClass = "";
    }
    names.clear();
  };
  return { tag, clear };
}

function parseRoute(rawUrl) {
  if (!rawUrl) return EMPTY_ROUTE;
  let url;
  try {
    url = new URL(rawUrl, location.origin);
  } catch {
    return EMPTY_ROUTE;
  }
  const path = url.pathname;
  const kind = STATIC_ROUTES[path];
  if (kind) return { kind, path, id: null, year: null };
  for (const entry of ROUTE_PATTERNS) {
    const match = path.match(entry.regex);
    if (match) return entry.make(path, match);
  }
  return EMPTY_ROUTE;
}

function classifyNavigation(fromRoute, toRoute) {
  if (fromRoute.kind === "wrapped" && toRoute.kind === "wrapped" && fromRoute.year !== toRoute.year) {
    return toRoute.year > fromRoute.year ? "wrapped-next" : "wrapped-prev";
  }
  if (fromRoute.kind !== toRoute.kind && TABS.has(fromRoute.kind) && TABS.has(toRoute.kind)) return "tab";
  if (toRoute.kind === "watchlist" && fromRoute.kind !== "watchlist") return "drill-in";
  const pair = `${fromRoute.kind}->${toRoute.kind}`;
  if (DRILL_IN_PAIRS.has(pair)) return "drill-in";
  if (DRILL_OUT_PAIRS.has(pair)) return "drill-out";
  return null;
}

function tagCard(session, card) {
  session.tag(cardArt(card), "vt-item-art", "vt-art");
  session.tag(card.querySelector(".card-progress"), "vt-wl-progress", "vt-surface");
  if (card.matches(".wrapped-poster-tile")) {
    session.tag(card.querySelector(".wrapped-poster-title"), "vt-item-title", "vt-text");
    session.tag(card.querySelector(".wrapped-poster-year"), "vt-item-year", "vt-text");
    return;
  }
  const isParent = card.dataset.featuredParent === "true";
  const isChoice = card.matches(".watch-now-choice");
  const isLineup = isChoice || card.dataset.surface === "lineup";
  if (isChoice || !isLineup)
    session.tag(card.querySelector(isChoice ? ".watch-now-source a" : ".card-title"), "vt-wl-title", "vt-text");
  const itemSelector = isLineup ? ".watch-now-choice-title, .card-title" : ".card-next-title";
  if (isLineup || !isParent)
    session.tag(card.querySelector(itemSelector), isParent ? "vt-item-parent" : "vt-item-title", "vt-text");
}

function tagGridSource(session, watchlistId, clickedLink) {
  const fallback = `.watchlist-card[data-watchlist-id="${watchlistId}"], .watch-now-choice[data-watchlist-id="${watchlistId}"], .wrapped-poster-tile[data-watchlist-id="${watchlistId}"]`;
  const card = thumbnailCardForLink(clickedLink) || document.querySelector(fallback);
  if (card && (!clickedLink || card.contains(clickedLink))) tagCard(session, card);
}

function tagLineupRow(session, id, clickedLink) {
  const link =
    clickedLink?.closest?.(".lineup-row-link") ||
    document.querySelector(`.lineup-row-link[href="/rotations/custom/${id}"]`);
  session.tag(link?.querySelector("span") || link, "vt-lineup-title", "vt-text");
}

function tagCrossDoc(session, fromRoute, toRoute, clickedLink) {
  if (toRoute.kind === "watchlist" && fromRoute.kind !== "watchlist")
    return tagGridSource(session, toRoute.id, clickedLink);
  if (fromRoute.kind === "watchlist" && toRoute.kind !== "watchlist") return tagGridSource(session, fromRoute.id, null);
  if (fromRoute.kind === "rotations" && toRoute.kind === "lineup")
    return tagLineupRow(session, toRoute.id, clickedLink);
  if (fromRoute.kind === "lineup" && toRoute.kind === "rotations") return tagLineupRow(session, fromRoute.id, null);
}

function tagPickerThumbs(session, lineupKey) {
  const picker = document.querySelector(`.watch-now-picker[data-watch-now-pick="${lineupKey}"]`);
  if (!picker) return;
  picker.querySelectorAll(".watch-now-thumb[data-watchlist-id]").forEach((thumb) => {
    session.tag(thumb, `vt-thumb-${thumb.dataset.watchlistId}`, "vt-art");
  });
  session.tag(picker.querySelector(".watch-now-picker-name"), "vt-lineup-title", "vt-text");
}

function tagStageThumbs(session) {
  document.querySelectorAll(".watch-now-choice[data-watchlist-id]").forEach((card) => {
    session.tag(cardArt(card), `vt-thumb-${card.dataset.watchlistId}`, "vt-art");
  });
}

function cleanupTransition(transition, session, onDone) {
  const ready = transition.ready.catch((error) => {
    if (error?.name !== "InvalidStateError") throw error;
  });
  void ready
    .then(() => transition.finished)
    .catch(() => undefined)
    .finally(() => {
      session.clear();
      onDone();
    });
}

function runCrossDoc(transition, fromRoute, toRoute, isOutgoing) {
  if (!transition || prefersReducedMotion()) return;
  const previous = isOutgoing ? outgoingSession : incomingSession;
  previous?.clear();
  const session = createTagSession();
  if (isOutgoing) outgoingSession = session;
  else incomingSession = session;
  const type = classifyNavigation(fromRoute, toRoute);
  if (type) transition.types.add(type);
  tagCrossDoc(session, fromRoute, toRoute, isOutgoing ? lastClickedLink : null);
  cleanupTransition(transition, session, () => {
    if (isOutgoing && outgoingSession === session) outgoingSession = null;
    if (!isOutgoing && incomingSession === session) incomingSession = null;
  });
}

function clearHtmxState() {
  htmxSession?.clear();
  htmxSession = null;
  htmxKind = null;
  htmxLineupKey = null;
}

function onPageShow({ persisted }) {
  if (!persisted) return;
  outgoingSession?.clear();
  incomingSession?.clear();
  outgoingSession = null;
  incomingSession = null;
  lastClickedLink = null;
  clearHtmxState();
}

function onHtmxBeforeTransition(event) {
  const element = event.detail?.elt || event.target;
  if (!(element instanceof Element)) return;
  if (prefersReducedMotion()) return void event.preventDefault();
  if (element.matches("[data-watch-now-pick]")) {
    htmxKind = "stage";
    htmxLineupKey = element.dataset.watchNowPick;
  } else if (element.matches("[data-watch-now-back]")) {
    htmxKind = "picker";
    htmxLineupKey = document.querySelector("[data-watch-now-stage]")?.dataset.watchNowStage || null;
  } else {
    return;
  }
  htmxSession?.clear();
  const session = createTagSession();
  htmxSession = session;
  if (htmxKind === "stage") tagPickerThumbs(session, htmxLineupKey);
  else tagStageThumbs(session);
}

function onHtmxAfterSwap() {
  if (!htmxKind) return;
  const kind = htmxKind;
  const key = htmxLineupKey;
  clearHtmxState();
  const active = document.activeViewTransition;
  if (prefersReducedMotion() || !active) return;
  const session = createTagSession();
  htmxSession = session;
  if (kind === "stage") tagStageThumbs(session);
  else tagPickerThumbs(session, key);
  cleanupTransition(active, session, () => {
    if (htmxSession === session) htmxSession = null;
  });
}

const { signal } = createPageController();
document.addEventListener(
  "click",
  ({ target }) => (lastClickedLink = target instanceof Element ? target.closest("a[href]") : null),
  { capture: true, signal },
);
window.addEventListener(
  "pageswap",
  ({ activation, viewTransition }) => {
    if (activation?.entry?.url)
      runCrossDoc(viewTransition, parseRoute(location.href), parseRoute(activation.entry.url), true);
  },
  { signal },
);
window.addEventListener(
  "pagereveal",
  ({ viewTransition }) => {
    runCrossDoc(
      viewTransition,
      parseRoute(window.navigation?.activation?.from?.url || ""),
      parseRoute(location.href),
      false,
    );
  },
  { signal },
);
window.addEventListener("pageshow", onPageShow, { signal });
document.addEventListener("htmx:beforeTransition", onHtmxBeforeTransition, { signal });
document.addEventListener("htmx:afterSwap", onHtmxAfterSwap, { signal });
document.addEventListener("htmx:swapError", clearHtmxState, { signal });
