import { createPageController } from "@janus/page-events";
import {
  classifyNavigation,
  createTagSession,
  parseRoute,
  tagCrossDocIncoming,
  tagCrossDocOutgoing,
  tagLineupPicker,
  tagLineupStage,
  tagTimelineViewSwitch,
  tagWatchNowCards,
  thumbnailCardForLink,
} from "@janus/view-transition-targets";

const HANDOFF_KEY = "janus.vt.handoff";
const HANDOFF_TTL_MS = 5000;
const prefersReducedMotion = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;
const isThumbnailRoute = (route) => route.kind === "watchlists" || route.kind === "lineup";

let lastClickedLink = null;
let outgoingSession = null;
let incomingSession = null;
let htmxSession = null;
let htmxKind = null;
let htmxLineupKey = null;

function writeHandoff(payload) {
  try {
    sessionStorage.setItem(HANDOFF_KEY, JSON.stringify({ ...payload, at: Date.now() }));
  } catch {
    return;
  }
}

function consumeHandoff(expectedPath) {
  try {
    const raw = sessionStorage.getItem(HANDOFF_KEY);
    if (!raw) return null;
    sessionStorage.removeItem(HANDOFF_KEY);
    const parsed = JSON.parse(raw);
    const fresh = Date.now() - Number(parsed?.at || 0) <= HANDOFF_TTL_MS;
    return fresh && parsed?.path === expectedPath ? parsed : null;
  } catch {
    return null;
  }
}

function clearHtmxState() {
  htmxSession?.clear();
  htmxSession = null;
  htmxKind = null;
  htmxLineupKey = null;
}

function clearAllSessions() {
  outgoingSession?.clear();
  incomingSession?.clear();
  outgoingSession = null;
  incomingSession = null;
  clearHtmxState();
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
      if (onDone) onDone();
    });
}

function openIndexTarget() {
  const target = document.querySelector("details[data-index-transition-target]");
  if (target instanceof HTMLDetailsElement) target.open = true;
}

function applyTransitionType(transition, fromRoute, toRoute) {
  const type = classifyNavigation(fromRoute, toRoute);
  if (type) transition.types.add(type);
}

function shouldOpenIndex(toRoute, fromRoute, handoff, isReload) {
  if (toRoute.kind !== "watchlist") return false;
  return handoff ? Boolean(handoff.fromThumbnail) : !isReload && isThumbnailRoute(fromRoute);
}

function onDocumentClick({ target }) {
  const link = target instanceof Element ? target.closest("a[href]") : null;
  lastClickedLink = link;
  if (!link) return;
  const toRoute = parseRoute(link.href);
  if (toRoute.kind !== "watchlist") return;
  const card = thumbnailCardForLink(link);
  writeHandoff({
    path: toRoute.path,
    fromThumbnail: Boolean(card),
    itemId: card ? Number(card.dataset.nextItemId || 0) || null : null,
    yearText: card?.querySelector(".wrapped-poster-year")?.textContent?.trim() || "",
  });
}

function onPageSwap({ activation, viewTransition }) {
  const entry = activation?.entry;
  if (!entry?.url || !viewTransition || prefersReducedMotion()) return;
  const fromRoute = parseRoute(location.href);
  const toRoute = parseRoute(entry.url);
  outgoingSession?.clear();
  const session = createTagSession();
  outgoingSession = session;
  applyTransitionType(viewTransition, fromRoute, toRoute);
  const details = tagCrossDocOutgoing(session, fromRoute, toRoute, lastClickedLink);
  if (toRoute.kind === "watchlist" && details) writeHandoff({ path: toRoute.path, ...details });
  cleanupTransition(viewTransition, session, () => {
    if (outgoingSession === session) outgoingSession = null;
  });
}

function onPageReveal({ viewTransition }) {
  const toRoute = parseRoute(location.href);
  const activation = window.navigation?.activation;
  const fromRoute = parseRoute(activation?.from?.url || "");
  const handoff = consumeHandoff(toRoute.path);
  if (shouldOpenIndex(toRoute, fromRoute, handoff, activation?.navigationType === "reload")) openIndexTarget();
  if (!viewTransition || prefersReducedMotion()) return;
  incomingSession?.clear();
  const session = createTagSession();
  incomingSession = session;
  applyTransitionType(viewTransition, fromRoute, toRoute);
  tagCrossDocIncoming(session, fromRoute, toRoute, handoff);
  cleanupTransition(viewTransition, session, () => {
    if (incomingSession === session) incomingSession = null;
  });
}

function onPageShow({ persisted }) {
  if (persisted) {
    clearAllSessions();
    lastClickedLink = null;
    return;
  }
  if ("onpagereveal" in window) return;
  const toRoute = parseRoute(location.href);
  if (toRoute.kind === "watchlist" && consumeHandoff(toRoute.path)?.fromThumbnail) openIndexTarget();
}

function detectHtmxTransition(element) {
  if (!(element instanceof Element)) return null;
  if (element.matches("[data-watch-now-pick]")) return { kind: "lineup-stage", key: element.dataset.watchNowPick };
  if (element.matches("[data-watch-now-back]")) {
    return {
      kind: "lineup-picker",
      key: document.querySelector("[data-watch-now-stage]")?.dataset.watchNowStage || null,
    };
  }
  if (element.closest("watchlist-view")) return { kind: "view-switch", key: null };
  if (element.closest(".watch-now-choice")) return { kind: "lineup-rotate", key: null };
  return null;
}

function applyHtmxTags(kind, session, key, isIncoming) {
  if (kind === "lineup-stage") return void (isIncoming ? tagLineupStage(session) : tagLineupPicker(session, key));
  if (kind === "lineup-picker") return void (isIncoming ? tagLineupPicker(session, key) : tagLineupStage(session));
  if (kind === "lineup-rotate") return void tagWatchNowCards(session);
  if (kind !== "view-switch") return;
  if (isIncoming && document.querySelector(".timeline")?.dataset.view === "index") openIndexTarget();
  tagTimelineViewSwitch(session);
}

function onHtmxBeforeTransition(event) {
  const meta = detectHtmxTransition(event.detail?.elt || event.target);
  if (!meta) return;
  htmxKind = meta.kind;
  htmxLineupKey = meta.key;
  if (prefersReducedMotion()) return void event.preventDefault();
  htmxSession?.clear();
  const session = createTagSession();
  htmxSession = session;
  applyHtmxTags(meta.kind, session, meta.key, false);
}

function focusAfterTransition(transition, selector) {
  const focus = () => document.querySelector(selector)?.focus?.();
  if (transition?.finished) void transition.finished.catch(() => undefined).finally(focus);
  else queueMicrotask(focus);
}

function onHtmxAfterSwap() {
  if (!htmxKind) return;
  const kind = htmxKind;
  const key = htmxLineupKey;
  htmxKind = null;
  htmxLineupKey = null;
  htmxSession?.clear();
  htmxSession = null;
  const active = document.activeViewTransition;
  if (kind === "lineup-stage" || kind === "lineup-picker") focusAfterTransition(active, "#watch-now .lineup-heading");
  if (prefersReducedMotion() || !active) return;
  const incoming = createTagSession();
  htmxSession = incoming;
  applyHtmxTags(kind, incoming, key, true);
  cleanupTransition(active, incoming, () => {
    if (htmxSession === incoming) htmxSession = null;
  });
}

const { signal } = createPageController();
document.addEventListener("click", onDocumentClick, { capture: true, signal });
window.addEventListener("pageswap", onPageSwap, { signal });
window.addEventListener("pagereveal", onPageReveal, { signal });
window.addEventListener("pageshow", onPageShow, { signal });
document.addEventListener("htmx:beforeTransition", onHtmxBeforeTransition, { signal });
document.addEventListener("htmx:afterSwap", onHtmxAfterSwap, { signal });
document.addEventListener("htmx:swapError", clearHtmxState, { signal });
