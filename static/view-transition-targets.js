const EMPTY_ROUTE = { kind: "other", path: "", id: null, year: null, lineup: null, watchlist: null };
const TABS = new Set(["watch-now", "watchlists", "search"]);
const COLLECTION_ROUTES = new Set(["watch-now", "watchlists", "lineup", "wrapped"]);
const OUTGOING_STORAGE_KEY = "janus-vt-outgoing";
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
const STAGE_HEADING_SELECTOR =
  ".watch-now-stage .lineup-heading-link span, .watch-now-stage .lineup-heading:not(:has(.lineup-heading-link))";
const CARD_FALLBACK = (id) =>
  `.watchlist-card[data-watchlist-id="${id}"], .watch-now-choice[data-watchlist-id="${id}"], .wrapped-poster-tile[data-watchlist-id="${id}"]`;
const cardArt = (card) =>
  card?.querySelector(".cover-frame") || card?.querySelector(".card-cover, .watch-now-choice-art, .wrapped-poster-art");
const thumbnailCardForLink = (link) =>
  link?.closest?.(".watchlist-card, .watch-now-choice, .wrapped-poster-tile") || null;

function isVisible(element) {
  if (!(element instanceof Element) || !element.isConnected || element.closest("[hidden]")) return false;
  const rect = element.getBoundingClientRect();
  return (
    rect.width > 0 &&
    rect.height > 0 &&
    rect.bottom > 0 &&
    rect.top < window.innerHeight &&
    rect.right > 0 &&
    rect.left < window.innerWidth
  );
}

function findVisible(selector) {
  for (const element of document.querySelectorAll(selector)) {
    if (isVisible(element)) return element;
  }
  return null;
}

function artImageSrc(element) {
  const image = element instanceof HTMLImageElement ? element : element?.querySelector("img");
  return image?.currentSrc || image?.getAttribute("src") || "";
}

export function createTagSession() {
  const names = new Set();
  const sources = new Map();
  const entries = [];
  const tag = (element, name, kind) => {
    if (!name || names.has(name) || !isVisible(element)) return false;
    names.add(name);
    element.style.viewTransitionName = name;
    if (kind) element.style.viewTransitionClass = kind;
    entries.push(element);
    return true;
  };
  const suppress = (element) => {
    if (!isVisible(element)) return false;
    element.style.viewTransitionName = "none";
    entries.push(element);
    return true;
  };
  const recordSource = (name, src) => {
    if (name && src) sources.set(name, src);
  };
  const clear = () => {
    for (const element of entries.splice(0)) {
      element.style.viewTransitionName = "";
      element.style.viewTransitionClass = "";
    }
    names.clear();
    sources.clear();
  };
  return { tag, suppress, recordSource, names, sources, clear };
}

export function saveOutgoing(session, toUrl) {
  try {
    const names = [...session.names];
    const sources = Object.fromEntries(session.sources);
    sessionStorage.setItem(
      OUTGOING_STORAGE_KEY,
      JSON.stringify({ from: location.href, to: toUrl, at: Date.now(), names, sources }),
    );
  } catch {
    // Storage unavailable; degrade without outgoing handoff.
  }
}

export function consumeOutgoing(fromUrl) {
  try {
    const raw = sessionStorage.getItem(OUTGOING_STORAGE_KEY);
    if (!raw) return null;
    sessionStorage.removeItem(OUTGOING_STORAGE_KEY);
    const data = JSON.parse(raw);
    const matches = fromUrl ? data?.from === fromUrl : data?.to === location.href;
    if (!matches || !Array.isArray(data.names) || Date.now() - data.at >= 10000) return null;
    return { from: data.from, names: new Set(data.names), sources: new Map(Object.entries(data.sources || {})) };
  } catch {
    return null;
  }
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
  const lineup = url.searchParams.get("lineup");
  const watchlist = url.searchParams.get("watchlist");
  const kind = STATIC_ROUTES[path];
  if (kind) return { kind, path, id: null, year: null, lineup, watchlist };
  for (const entry of ROUTE_PATTERNS) {
    const match = path.match(entry.regex);
    if (match) return { ...entry.make(path, match), lineup, watchlist };
  }
  return { ...EMPTY_ROUTE, lineup, watchlist };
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

function tagShared(session, element, name, kind, outgoing, requireSameSrc = false) {
  if (!element || !name) return false;
  const src = artImageSrc(element);
  if (outgoing && (!outgoing.names.has(name) || (requireSameSrc && (!src || outgoing.sources.get(name) !== src)))) {
    return false;
  }
  if (!session.tag(element, name, kind)) return false;
  if (!outgoing && src) session.recordSource(name, src);
  return true;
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
  const clicked = thumbnailCardForLink(clickedLink);
  const valid = clicked && clicked.contains(clickedLink) && isVisible(clicked) ? clicked : null;
  const card = valid || findVisible(CARD_FALLBACK(watchlistId));
  if (card) return void tagCard(session, card);
  if (!clickedLink)
    session.tag(findVisible(`.watch-now-thumb[data-watchlist-id="${watchlistId}"]`), "vt-item-art", "vt-art");
}

function tagLineupRow(session, id, clickedLink) {
  const link =
    clickedLink?.closest?.(".lineup-row-link") ||
    document.querySelector(`.lineup-row-link[href="/rotations/custom/${id}"]`);
  session.tag(link?.querySelector("span") || link, "vt-lineup-title", "vt-text");
}

export function tagPickerThumbs(session, lineupKey, outgoing = null, requireSameSrc = false) {
  const picker = document.querySelector(`.watch-now-picker[data-watch-now-pick="${lineupKey}"]`);
  if (!picker) return;
  picker.querySelectorAll(".watch-now-thumb[data-watchlist-id]").forEach((thumb) => {
    tagShared(session, thumb, `vt-wl-art-${thumb.dataset.watchlistId}`, "vt-art", outgoing, requireSameSrc);
  });
  session.tag(picker.querySelector(".watch-now-picker-name"), "vt-lineup-title", "vt-text");
}

export function tagStageThumbs(session, outgoing = null, requireSameSrc = false) {
  document.querySelectorAll(".watch-now-choice[data-watchlist-id]").forEach((card) => {
    tagShared(session, cardArt(card), `vt-wl-art-${card.dataset.watchlistId}`, "vt-art", outgoing, requireSameSrc);
  });
}

function tagWatchNowArts(session, otherRoute, outgoing, requireSameSrc) {
  const stage = document.querySelector("[data-watch-now-stage]");
  if (stage) {
    if (otherRoute.kind === "lineup" && stage.dataset.watchNowStage !== `custom-${otherRoute.id}`) {
      session.suppress(findVisible(STAGE_HEADING_SELECTOR));
    }
    return void tagStageThumbs(session, outgoing, requireSameSrc);
  }
  const priorityKey = otherRoute.kind === "lineup" ? `custom-${otherRoute.id}` : otherRoute.lineup;
  if (priorityKey) tagPickerThumbs(session, priorityKey, outgoing, requireSameSrc);
  document.querySelectorAll(".watch-now-thumb[data-watchlist-id]").forEach((thumb) => {
    tagShared(session, thumb, `vt-wl-art-${thumb.dataset.watchlistId}`, "vt-art", outgoing, requireSameSrc);
  });
}

function tagCollectionArts(session, route, otherRoute, outgoing, requireSameSrc) {
  if (route.kind === "watch-now") return void tagWatchNowArts(session, otherRoute, outgoing, requireSameSrc);
  const selector =
    route.kind === "wrapped" ? ".wrapped-poster-tile[data-watchlist-id]" : ".watchlist-card[data-watchlist-id]";
  const exactSrc = requireSameSrc || route.kind === "wrapped";
  document.querySelectorAll(selector).forEach((card) => {
    tagShared(session, cardArt(card), `vt-wl-art-${card.dataset.watchlistId}`, "vt-art", outgoing, exactSrc);
  });
}

function tagLineupNames(session, route, outgoing) {
  if (route.kind === "rotations") {
    document.querySelectorAll("li.lineup-manage-item[data-lineup-key]").forEach((row) => {
      tagShared(
        session,
        row.querySelector(".lineup-row-link, .lineup-row-name"),
        `vt-lineup-name-${row.dataset.lineupKey}`,
        "vt-text",
        outgoing,
      );
    });
    return;
  }
  const stage = document.querySelector("[data-watch-now-stage]");
  if (stage) {
    tagShared(
      session,
      findVisible(STAGE_HEADING_SELECTOR),
      `vt-lineup-name-${stage.dataset.watchNowStage}`,
      "vt-text",
      outgoing,
    );
    return;
  }
  document.querySelectorAll(".watch-now-picker[data-watch-now-pick]").forEach((picker) => {
    tagShared(
      session,
      picker.querySelector(".watch-now-picker-name"),
      `vt-lineup-name-${picker.dataset.watchNowPick}`,
      "vt-text",
      outgoing,
    );
  });
}

function tagSearchContextTitle(session, watchlistId) {
  const card = findVisible(
    `.watchlist-card[data-watchlist-id="${watchlistId}"], .watch-now-choice[data-watchlist-id="${watchlistId}"]`,
  );
  const isChoice = card?.matches(".watch-now-choice");
  if (!card || (!isChoice && card.dataset.surface === "lineup")) return;
  session.tag(card.querySelector(isChoice ? ".watch-now-source a" : ".card-title"), "vt-wl-title", "vt-text");
}

function tagDetailCrossDoc(session, fromRoute, toRoute, isOutgoing, clickedLink) {
  if (toRoute.kind === "watchlist" && fromRoute.kind !== "watchlist") {
    if (isOutgoing) tagGridSource(session, toRoute.id, clickedLink);
    return true;
  }
  if (fromRoute.kind === "watchlist" && toRoute.kind !== "watchlist") {
    if (!isOutgoing) tagGridSource(session, fromRoute.id, null);
    return true;
  }
  const pair = `${fromRoute.kind}->${toRoute.kind}`;
  if (pair === "rotations->lineup") {
    if (isOutgoing) tagLineupRow(session, toRoute.id, clickedLink);
    return true;
  }
  if (pair === "lineup->rotations") {
    if (!isOutgoing) tagLineupRow(session, fromRoute.id, null);
    return true;
  }
  return false;
}

export function tagCrossDoc(session, fromRoute, toRoute, { isOutgoing, clickedLink, outgoing }) {
  if (tagDetailCrossDoc(session, fromRoute, toRoute, isOutgoing, clickedLink)) return;
  const activeRoute = isOutgoing ? fromRoute : toRoute;
  const otherRoute = isOutgoing ? toRoute : fromRoute;
  const pair = `${fromRoute.kind}->${toRoute.kind}`;
  if (pair === "rotations->watch-now" || pair === "watch-now->rotations") {
    return void tagLineupNames(session, activeRoute, outgoing);
  }
  if (COLLECTION_ROUTES.has(fromRoute.kind) && COLLECTION_ROUTES.has(toRoute.kind)) {
    const requireSameSrc = fromRoute.kind === "wrapped" || toRoute.kind === "wrapped";
    return void tagCollectionArts(session, activeRoute, otherRoute, outgoing, requireSameSrc);
  }
  if (otherRoute.kind === "search" && otherRoute.watchlist) tagSearchContextTitle(session, otherRoute.watchlist);
}
