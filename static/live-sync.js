import { createPageController } from "@janus/page-events";

const LIVE_REFRESH_IDS = new Set([
  "watchlist-refresh",
  "watch-now-refresh",
  "lineups-refresh",
  "lineup-detail-refresh",
]);
const REFRESH_DELIVERY = { live: "live", held: "held" };
const LOCAL_WRITE_QUIET_MS = 2000;

const { signal } = createPageController();
let source = null;
let streamController = null;
let lastEventId = "";
let revalidateQueued = false;
let refreshDelivery = REFRESH_DELIVERY.live;
let quietUntil = 0;

const pageIsEditing = () => document.querySelector("dialog[open]") !== null;
const requestVerb = ({ requestConfig } = {}) => requestConfig?.verb?.toLowerCase?.() ?? "";
const armLocalWriteQuiet = () => (quietUntil = performance.now() + LOCAL_WRITE_QUIET_MS);

function dispatchInvalidation(detail) {
  if (performance.now() < quietUntil) return;
  if (pageIsEditing()) return void (refreshDelivery = REFRESH_DELIVERY.held);
  document.body.dispatchEvent(new CustomEvent("live-invalidate", { bubbles: true, detail }));
}

function onBeforeSwap({ detail }) {
  const elt = detail?.elt;
  if (!(elt instanceof Element) || !LIVE_REFRESH_IDS.has(elt.id) || !pageIsEditing()) return;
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

function readPayload(data) {
  try {
    return JSON.parse(data);
  } catch {
    return { full: true };
  }
}

function onInvalidate({ lastEventId: eventId, data }) {
  if (eventId) lastEventId = eventId;
  dispatchInvalidation(readPayload(data));
}

function onRefresh({ lastEventId: eventId }) {
  if (eventId) lastEventId = eventId;
  dispatchInvalidation({ full: true });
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
  source = new EventSource(lastEventId ? `/sync?last=${encodeURIComponent(lastEventId)}` : "/sync");
  source.addEventListener("invalidate", onInvalidate, { signal: streamSignal });
  source.addEventListener("refresh", onRefresh, { signal: streamSignal });
}

function revalidate() {
  if (revalidateQueued) return;
  revalidateQueued = true;
  queueMicrotask(() => {
    revalidateQueued = false;
    dispatchInvalidation({ full: true });
    if (!source || source.readyState === EventSource.CLOSED) openSync();
  });
}

function reopen() {
  quietUntil = 0;
  closeSync();
  revalidate();
}

document.body.addEventListener(
  "htmx:beforeRequest",
  ({ detail }) => requestVerb(detail) === "post" && armLocalWriteQuiet(),
  { signal },
);
document.body.addEventListener(
  "htmx:afterRequest",
  ({ detail }) => detail?.successful && requestVerb(detail) === "post" && armLocalWriteQuiet(),
  { signal },
);
document.body.addEventListener("htmx:beforeSwap", onBeforeSwap, { signal });
document.addEventListener("close", onDialogClose, { signal, capture: true });
document.addEventListener(
  "visibilitychange",
  () => document.visibilityState === "visible" && revalidate(),
  { signal },
);
window.addEventListener("pagehide", closeSync, { signal });
window.addEventListener("pageshow", ({ persisted }) => persisted && reopen(), { signal });
document.addEventListener("resume", reopen, { signal });
signal.addEventListener("abort", closeSync, { once: true });

openSync();
