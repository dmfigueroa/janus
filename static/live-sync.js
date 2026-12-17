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
let revalidateQueued = false;
let refreshWhileEditing = false;
let quietUntil = 0;
let quietTimer = 0;
let deferredWhileQuiet = false;

function pageIsEditing() {
  return document.querySelector("dialog[open]") !== null;
}

function isLiveRefreshElement(element) {
  return element instanceof Element && LIVE_REFRESH_IDS.has(element.id);
}

function dispatchInvalidation(detail) {
  if (performance.now() < quietUntil) {
    deferredWhileQuiet = true;
    return;
  }
  if (pageIsEditing()) {
    refreshWhileEditing = true;
    return;
  }
  document.body.dispatchEvent(new CustomEvent("live-invalidate", { bubbles: true, detail }));
}

function flushDeferredQuiet() {
  quietTimer = 0;
  if (!deferredWhileQuiet) return;
  deferredWhileQuiet = false;
  dispatchInvalidation({ full: true });
}

function armLocalWriteQuiet() {
  quietUntil = performance.now() + LOCAL_WRITE_QUIET_MS;
  deferredWhileQuiet = false;
  clearTimeout(quietTimer);
  quietTimer = setTimeout(flushDeferredQuiet, LOCAL_WRITE_QUIET_MS);
}

function onAfterRequest(event) {
  const detail = event.detail;
  if (!detail?.successful) return;
  const verb = detail.requestConfig?.verb?.toLowerCase?.() ?? "";
  if (verb !== "post") return;
  armLocalWriteQuiet();
}

function onBeforeSwap(event) {
  const detail = event.detail;
  if (!isLiveRefreshElement(detail?.elt)) return;
  if (!pageIsEditing()) return;
  detail.shouldSwap = false;
  refreshWhileEditing = true;
}

function onDialogClose() {
  if (pageIsEditing() || !refreshWhileEditing) return;
  refreshWhileEditing = false;
  document.body.dispatchEvent(
    new CustomEvent("live-invalidate", { bubbles: true, detail: { full: true } }),
  );
}

function syncUrl() {
  if (lastEventId === "") return "/sync";
  return `/sync?last=${encodeURIComponent(lastEventId)}`;
}

function rememberEvent(event) {
  if (event.lastEventId) lastEventId = event.lastEventId;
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

function openSync() {
  source?.close();
  streamController?.abort();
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
  source?.close();
  revalidate();
}

function onPageShow(event) {
  if (!event.persisted) return;
  reopen();
}

function onResume() {
  reopen();
}

document.body.addEventListener("htmx:afterRequest", onAfterRequest, { signal });
document.body.addEventListener("htmx:beforeSwap", onBeforeSwap, { signal });
document.addEventListener("close", onDialogClose, { signal, capture: true });
document.addEventListener("visibilitychange", onVisible, { signal });
window.addEventListener("pageshow", onPageShow, { signal });
document.addEventListener("resume", onResume, { signal });
signal.addEventListener(
  "abort",
  () => {
    clearTimeout(quietTimer);
    source?.close();
    streamController?.abort();
  },
  { once: true },
);

openSync();
