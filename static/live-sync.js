import { createPageController } from "@janus/page-events";

const LIVE_REFRESH_IDS = new Set([
  "watchlist-refresh",
  "watch-now-refresh",
  "lineups-refresh",
  "lineup-detail-refresh",
]);
const LOCAL_WRITE_QUIET_MS = 2000;

const { signal } = createPageController();
let source = null;
let streamController = null;
let lastEventId = "";
const REFRESH_DELIVERY = { live: "live", held: "held" };
let revalidateQueued = false;
let refreshDelivery = REFRESH_DELIVERY.live;
let quietUntil = 0;

function pageIsEditing() {
  return document.querySelector("dialog[open]") !== null;
}

function isLiveRefreshElement(element) {
  return element instanceof Element && LIVE_REFRESH_IDS.has(element.id);
}

function requestVerb({ requestConfig } = {}) {
  return requestConfig?.verb?.toLowerCase?.() ?? "";
}

function armLocalWriteQuiet() {
  quietUntil = performance.now() + LOCAL_WRITE_QUIET_MS;
}

function inLocalWriteQuiet() {
  return performance.now() < quietUntil;
}

function dispatchInvalidation(detail) {
  if (inLocalWriteQuiet()) return;
  if (pageIsEditing()) {
    refreshDelivery = REFRESH_DELIVERY.held;
    return;
  }
  document.body.dispatchEvent(new CustomEvent("live-invalidate", { bubbles: true, detail }));
}

function onBeforeRequest({ detail }) {
  if (requestVerb(detail) !== "post") return;
  armLocalWriteQuiet();
}

function onAfterRequest({ detail }) {
  if (!detail?.successful) return;
  if (requestVerb(detail) !== "post") return;
  armLocalWriteQuiet();
}

function onBeforeSwap({ detail }) {
  if (!isLiveRefreshElement(detail?.elt)) return;
  if (!pageIsEditing()) return;
  detail.shouldSwap = false;
  refreshDelivery = REFRESH_DELIVERY.held;
}

function onDialogClose() {
  if (pageIsEditing() || refreshDelivery !== REFRESH_DELIVERY.held) return;
  refreshDelivery = REFRESH_DELIVERY.live;
  document.body.dispatchEvent(
    new CustomEvent("live-invalidate", { bubbles: true, detail: { full: true } }),
  );
}

function syncUrl() {
  if (lastEventId === "") return "/sync";
  return `/sync?last=${encodeURIComponent(lastEventId)}`;
}

function rememberEvent({ lastEventId: eventId }) {
  if (eventId) lastEventId = eventId;
}

function readPayload(data) {
  try {
    return JSON.parse(data);
  } catch {
    return { full: true };
  }
}

function onInvalidate(event) {
  rememberEvent(event);
  dispatchInvalidation(readPayload(event.data));
}

function onRefresh(event) {
  rememberEvent(event);
  dispatchInvalidation({ full: true });
}

function streamIsClosed() {
  return !source || source.readyState === EventSource.CLOSED;
}

function closeSync() {
  source?.close();
  source = null;
  streamController?.abort();
  streamController = null;
}

function openSync() {
  closeSync();
  streamController = new AbortController();
  const { signal: streamSignal } = streamController;
  source = new EventSource(syncUrl());
  source.addEventListener("invalidate", onInvalidate, { signal: streamSignal });
  source.addEventListener("refresh", onRefresh, { signal: streamSignal });
}

function flushRevalidate() {
  revalidateQueued = false;
  dispatchInvalidation({ full: true });
  if (!streamIsClosed()) return;
  openSync();
}

function revalidate() {
  if (revalidateQueued) return;
  revalidateQueued = true;
  queueMicrotask(flushRevalidate);
}

function onVisible() {
  if (document.visibilityState !== "visible") return;
  revalidate();
}

function reopen() {
  quietUntil = 0;
  closeSync();
  revalidate();
}

function onPageHide() {
  closeSync();
}

function onPageShow({ persisted }) {
  if (!persisted) return;
  reopen();
}

function onResume() {
  reopen();
}

document.body.addEventListener("htmx:beforeRequest", onBeforeRequest, { signal });
document.body.addEventListener("htmx:afterRequest", onAfterRequest, { signal });
document.body.addEventListener("htmx:beforeSwap", onBeforeSwap, { signal });
document.addEventListener("close", onDialogClose, { signal, capture: true });
document.addEventListener("visibilitychange", onVisible, { signal });
window.addEventListener("pagehide", onPageHide, { signal });
window.addEventListener("pageshow", onPageShow, { signal });
document.addEventListener("resume", onResume, { signal });
signal.addEventListener("abort", closeSync, { once: true });

openSync();
