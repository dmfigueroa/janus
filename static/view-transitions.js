import { createPageController } from "@janus/page-events";

const EMPTY_ROUTE = { kind: "other", id: null, year: null };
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
  { regex: /^\/watchlists\/(\d+)$/, make: (match) => ({ kind: "watchlist", id: match[1], year: null }) },
  { regex: /^\/rotations\/custom\/(\d+)$/, make: (match) => ({ kind: "lineup", id: match[1], year: null }) },
  { regex: /^\/wrapped\/(\d{4})$/, make: (match) => ({ kind: "wrapped", id: null, year: Number(match[1]) }) },
];
const prefersReducedMotion = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;

let lastClickedLink = null;
let taggedElements = [];

function parseRoute(rawUrl) {
  if (!rawUrl) return EMPTY_ROUTE;
  let url;
  try {
    url = new URL(rawUrl, location.origin);
  } catch {
    return EMPTY_ROUTE;
  }
  const kind = STATIC_ROUTES[url.pathname];
  if (kind) return { kind, id: null, year: null };
  for (const entry of ROUTE_PATTERNS) {
    const match = url.pathname.match(entry.regex);
    if (match) return entry.make(match);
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

function clearTagged() {
  for (const element of taggedElements.splice(0)) {
    element.style.viewTransitionName = "";
    element.style.viewTransitionClass = "";
  }
}

function tagWrappedTile(tile, watchlistId) {
  clearTagged();
  if (!tile || !watchlistId) return;
  const targets = [
    [tile.querySelector(".wrapped-poster-art"), `vt-wl-art-${watchlistId}`, "vt-art"],
    [tile.querySelector(".wrapped-poster-title"), `vt-wl-item-${watchlistId}`, "vt-text"],
    [tile.querySelector(".wrapped-poster-year"), `vt-wl-year-${watchlistId}`, "vt-text"],
  ];
  for (const [element, name, kind] of targets) {
    if (!element) continue;
    element.style.viewTransitionName = name;
    element.style.viewTransitionClass = kind;
    taggedElements.push(element);
  }
}

function applyNavigationType(transition, fromRoute, toRoute) {
  if (!transition || prefersReducedMotion()) return;
  const type = classifyNavigation(fromRoute, toRoute);
  if (type) transition.types.add(type);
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
    if (!activation?.entry?.url || !viewTransition || prefersReducedMotion()) return;
    const fromRoute = parseRoute(location.href);
    const toRoute = parseRoute(activation.entry.url);
    applyNavigationType(viewTransition, fromRoute, toRoute);
    if (fromRoute.kind === "wrapped" && toRoute.kind === "watchlist") {
      tagWrappedTile(lastClickedLink?.closest(".wrapped-poster-tile"), toRoute.id);
      const ready = viewTransition.ready.catch((error) => {
        if (error?.name !== "InvalidStateError") throw error;
      });
      void ready
        .then(() => viewTransition.finished)
        .catch(() => undefined)
        .finally(clearTagged);
    }
  },
  { signal },
);
window.addEventListener(
  "pagereveal",
  ({ viewTransition }) => {
    applyNavigationType(
      viewTransition,
      parseRoute(window.navigation?.activation?.from?.url || ""),
      parseRoute(location.href),
    );
  },
  { signal },
);
window.addEventListener(
  "pageshow",
  ({ persisted }) => {
    if (!persisted) return;
    lastClickedLink = null;
    clearTagged();
  },
  { signal },
);
document.addEventListener(
  "htmx:beforeTransition",
  (event) => {
    if (prefersReducedMotion()) event.preventDefault();
  },
  { signal },
);
