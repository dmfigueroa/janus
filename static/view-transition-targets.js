const EMPTY_ROUTE = { kind: "other", path: "", id: null, year: null, lineup: null };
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
const ROUTE_PATTERNS = [
  {
    regex: /^\/watchlists\/(\d+)$/,
    make: (path, match) => ({ kind: "watchlist", path, id: match[1], year: null, lineup: null }),
  },
  {
    regex: /^\/rotations\/custom\/(\d+)$/,
    make: (path, match) => ({ kind: "lineup", path, id: match[1], year: null, lineup: null }),
  },
  {
    regex: /^\/wrapped\/(\d{4})$/,
    make: (path, match) => ({ kind: "wrapped", path, id: null, year: Number(match[1]), lineup: null }),
  },
];
const STATIC_ROUTES = { "/": "watch-now", "/watchlists": "watchlists", "/search": "search", "/rotations": "rotations" };
const LINEUP_SOURCES = new Set(["watch-now", "rotations"]);

const isVisible = (element) => {
  if (!(element instanceof Element) || !element.isConnected || element.closest("[hidden]")) return false;
  const rect = element.getBoundingClientRect();
  return rect.width > 0 && rect.height > 0 && rect.bottom > 0 && rect.top < window.innerHeight;
};

export function createTagSession() {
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

export function parseRoute(rawUrl) {
  if (!rawUrl) return EMPTY_ROUTE;
  let url;
  try {
    url = new URL(rawUrl, location.origin);
  } catch {
    return EMPTY_ROUTE;
  }
  const path = url.pathname;
  const kind = STATIC_ROUTES[path];
  if (kind) return { kind, path, id: null, year: null, lineup: url.searchParams.get("lineup") };
  for (const entry of ROUTE_PATTERNS) {
    const match = path.match(entry.regex);
    if (match) return entry.make(path, match);
  }
  return EMPTY_ROUTE;
}

export function classifyNavigation(fromRoute, toRoute) {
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

const cardArt = (card) =>
  card?.querySelector(".cover-frame") || card?.querySelector(".card-cover, .watch-now-choice-art, .wrapped-poster-art");

export const thumbnailCardForLink = (link) =>
  link?.closest?.(".watchlist-card, .watch-now-choice, .wrapped-poster-tile") || null;

function tagWrappedCard(session, card) {
  const yearEl = card.querySelector(".wrapped-poster-year");
  session.tag(card.querySelector(".wrapped-poster-title"), "vt-item-title", "vt-text");
  session.tag(yearEl, "vt-item-year", "vt-text");
  return { fromThumbnail: true, itemId: null, yearText: yearEl?.textContent?.trim() || "" };
}

function tagListCard(session, card) {
  const isParent = card.dataset.featuredParent === "true";
  const isChoice = card.matches(".watch-now-choice");
  const isLineup = isChoice || card.dataset.surface === "lineup";
  const listTitle = isChoice ? ".watch-now-source a" : ".card-title";
  if (isChoice || !isLineup) session.tag(card.querySelector(listTitle), "vt-wl-title", "vt-text");
  const itemSelector = isLineup ? ".watch-now-choice-title, .card-title" : ".card-next-title";
  const titleName = isParent ? "vt-item-parent" : "vt-item-title";
  if (isLineup || !isParent) session.tag(card.querySelector(itemSelector), titleName, "vt-text");
  return { fromThumbnail: true, itemId: Number(card.dataset.nextItemId || 0) || null, yearText: "" };
}

function tagCardToWatchlist(session, card) {
  session.tag(cardArt(card), "vt-item-art", "vt-art");
  session.tag(card.querySelector(".card-progress"), "vt-wl-progress", "vt-surface");
  return card.matches(".wrapped-poster-tile") ? tagWrappedCard(session, card) : tagListCard(session, card);
}

function tagWatchlistSource(session, toId, clickedLink) {
  const fallback = `.watchlist-card[data-watchlist-id="${toId}"], .watch-now-choice[data-watchlist-id="${toId}"], .wrapped-poster-tile[data-watchlist-id="${toId}"]`;
  const card = thumbnailCardForLink(clickedLink) || document.querySelector(fallback);
  if (card && (!clickedLink || card.contains(clickedLink))) return tagCardToWatchlist(session, card);
  const titleLink = clickedLink?.closest?.(".search-context-target a, .wrapped-tile a, .wrapped-done-chip a");
  if (titleLink) session.tag(titleLink.querySelector("strong") || titleLink, "vt-wl-title", "vt-text");
  return { fromThumbnail: false, itemId: null, yearText: "" };
}

function tagWatchlistDetail(session, itemId, includeYear) {
  session.tag(document.querySelector(".watchlist-header h1"), "vt-wl-title", "vt-text");
  session.tag(document.querySelector("#watchlist-progress .progress-track"), "vt-wl-progress", "vt-surface");
  const row =
    (itemId && document.querySelector(`article[data-item-id="${itemId}"]`)) ||
    document.querySelector("article.is-up-next") ||
    document.querySelector("article[data-item-id]");
  if (!row) return;
  const openArt = row.closest(".timeline[data-view='reel']")
    ? row.querySelector(".timeline-art")
    : row.querySelector("details[open] .timeline-art");
  session.tag(openArt, "vt-item-art", "vt-art");
  session.tag(row.querySelector("h3"), "vt-item-title", "vt-text");
  session.tag(row.querySelector(".item-parent"), "vt-item-parent", "vt-text");
  if (includeYear) session.tag(row.querySelector(".item-meta-date"), "vt-item-year", "vt-text");
}

function tagLineupCards(session) {
  document
    .querySelectorAll(".watchlist-card[data-watchlist-id], .watch-now-choice[data-watchlist-id]")
    .forEach((card, index) => {
      if (index >= 3) return;
      const id = card.dataset.watchlistId;
      session.tag(cardArt(card), `vt-card-art-${id}`, "vt-art");
      session.tag(card.querySelector(".watch-now-choice-title, .card-title"), `vt-card-title-${id}`, "vt-text");
      session.tag(card.querySelector(".watch-now-item-sub, .card-next"), `vt-card-sub-${id}`, "vt-text");
    });
}

function tagLineupHeadingByHref(session, id, clickedLink) {
  const selector = `.lineup-heading-link[href="/rotations/custom/${id}"], .lineup-row-link[href="/rotations/custom/${id}"]`;
  const link = clickedLink?.closest?.(".lineup-heading-link, .lineup-row-link") || document.querySelector(selector);
  session.tag(link?.querySelector("span") || link, "vt-lineup-title", "vt-text");
}

function tagWrappedHeading(session) {
  session.tag(document.querySelector(".janus-end-banner-label, .wrapped-heading-label"), "vt-wrapped-label", "vt-text");
  session.tag(document.querySelector(".janus-end-banner-year, .wrapped-heading-year"), "vt-wrapped-year", "vt-text");
}

function tagLineupTransition(session, fromRoute, toRoute, clickedLink) {
  if (toRoute.kind === "lineup" && LINEUP_SOURCES.has(fromRoute.kind)) {
    tagLineupHeadingByHref(session, toRoute.id, clickedLink);
    if (fromRoute.kind === "watch-now") tagLineupCards(session);
    return true;
  }
  if (fromRoute.kind === "lineup") {
    session.tag(document.querySelector(".lineup-detail-header h1"), "vt-lineup-title", "vt-text");
    if (toRoute.kind === "watch-now") tagLineupCards(session);
    return true;
  }
  return false;
}

export function tagCrossDocOutgoing(session, fromRoute, toRoute, clickedLink) {
  if (toRoute.kind === "watchlist" && fromRoute.kind !== "watchlist") {
    return tagWatchlistSource(session, toRoute.id, clickedLink);
  }
  if (fromRoute.kind === "watchlist" && toRoute.kind === "search") {
    return void session.tag(document.querySelector(".watchlist-header h1"), "vt-wl-title", "vt-text");
  }
  if (fromRoute.kind === "watchlist") return void tagWatchlistDetail(session, null, toRoute.kind === "wrapped");
  if (tagLineupTransition(session, fromRoute, toRoute, clickedLink)) return null;
  if (toRoute.kind === "wrapped" || fromRoute.kind === "wrapped") tagWrappedHeading(session);
  return null;
}

export function tagCrossDocIncoming(session, fromRoute, toRoute, handoff) {
  if (toRoute.kind === "watchlist") {
    return void tagWatchlistDetail(session, handoff?.itemId, fromRoute.kind === "wrapped");
  }
  if (toRoute.kind === "search" && fromRoute.kind === "watchlist") {
    return void session.tag(document.querySelector(".search-context-target a"), "vt-wl-title", "vt-text");
  }
  if (fromRoute.kind === "watchlist") return void tagWatchlistSource(session, fromRoute.id, null);
  if (tagLineupTransition(session, toRoute, fromRoute, null)) return;
  if (toRoute.kind === "wrapped" || fromRoute.kind === "wrapped") tagWrappedHeading(session);
}

export function tagLineupPicker(session, lineupKey) {
  const picker = document.querySelector(`.watch-now-picker[data-watch-now-pick="${lineupKey}"]`);
  if (!picker) return;
  picker.querySelectorAll(".watch-now-thumb[data-watchlist-id]").forEach((thumb) => {
    session.tag(thumb, `vt-thumb-${thumb.dataset.watchlistId}`, "vt-art");
  });
  session.tag(picker.querySelector(".watch-now-picker-name"), "vt-lineup-title", "vt-text");
}

export function tagLineupStage(session) {
  document.querySelectorAll(".watch-now-choice[data-watchlist-id]").forEach((card) => {
    session.tag(cardArt(card), `vt-thumb-${card.dataset.watchlistId}`, "vt-art");
  });
  const heading = document.querySelector(".watch-now-stage .lineup-heading");
  session.tag(heading?.querySelector("span") || heading, "vt-lineup-title", "vt-text");
}

export function tagWatchNowCards(session) {
  document.querySelectorAll(".watch-now-choice[data-watchlist-id]").forEach((card) => {
    session.tag(card, `vt-choice-${card.dataset.watchlistId}`, "vt-card");
  });
}

export function tagTimelineViewSwitch(session) {
  let rowCount = 0;
  document.querySelectorAll(".timeline article[data-item-id]").forEach((row) => {
    if (rowCount >= 12 || !isVisible(row)) return;
    const id = row.dataset.itemId;
    rowCount += 1;
    session.tag(row.querySelector("h3"), `vt-row-title-${id}`, "vt-text");
    session.tag(row.querySelector(".item-meta-date"), `vt-row-date-${id}`, "vt-text");
    session.tag(row.querySelector(".item-parent"), `vt-row-parent-${id}`, "vt-text");
    const art = row.closest(".timeline[data-view='reel']")
      ? row.querySelector(".timeline-art")
      : row.querySelector("details[open] .timeline-art");
    session.tag(art, `vt-row-art-${id}`, "vt-art");
  });
  let yearCount = 0;
  document.querySelectorAll(".timeline .timeline-year h2").forEach((heading) => {
    const label = heading.textContent.trim().replaceAll(/\W+/g, "-");
    if (yearCount < 6 && label && session.tag(heading, `vt-year-${label}`, "vt-text")) yearCount += 1;
  });
  let runCount = 0;
  document.querySelectorAll(".timeline details.watched-run[id]").forEach((run) => {
    if (runCount < 4 && session.tag(run.querySelector(".watched-run-range"), `vt-run-${run.id}`, "vt-text"))
      runCount += 1;
  });
}
