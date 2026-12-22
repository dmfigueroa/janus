import { createPageController } from "@janus/page-events";

const LIVE_REFRESH_IDS = new Set([
  "watchlist-refresh",
  "watch-now-refresh",
  "lineups-refresh",
  "lineup-detail-refresh",
]);

const REFRESH_DELIVERY = { live: "live", held: "held" };

const { signal } = createPageController();

let source = null;
let streamController = null;
let lastEventId = "";
let revalidateQueued = false;
let refreshDelivery = REFRESH_DELIVERY.live;
let quietUntil = 0;
const pageIsEditing = () => document.querySelector("dialog[open]") !== null;
const isPost = ({ requestConfig } = {}) => requestConfig?.verb?.toLowerCase?.() === "post";

const armQuiet = () => (quietUntil = performance.now() + 2000);
const emit = (detail) => document.body.dispatchEvent(new CustomEvent("live-invalidate", { bubbles: true, detail }));

function dispatchInvalidation(detail) {
  if (pageIsEditing()) return void (refreshDelivery = REFRESH_DELIVERY.held);
  emit(detail);
}

function dispatchRemoteInvalidation(detail) {
  if (performance.now() < quietUntil) return;
  dispatchInvalidation(detail);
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
  emit({ full: true });
}

function onInvalidate({ lastEventId: eventId, data }) {
  if (eventId) lastEventId = eventId;
  let payload = { full: true };
  try {
    payload = JSON.parse(data);
  } catch {}
  dispatchRemoteInvalidation(payload);
}

function closeSync() {
  source?.close();
  streamController?.abort();
  source = streamController = null;
}

function ensureSync() {
  if (hasLiveRefreshTarget() && (!source || source.readyState === EventSource.CLOSED)) openSync();
}

function openSync() {
  closeSync();
  streamController = new AbortController();
  const { signal: streamSignal } = streamController;
  source = new EventSource(lastEventId ? `/sync?last=${encodeURIComponent(lastEventId)}` : "/sync");
  source.addEventListener("invalidate", onInvalidate, { signal: streamSignal });
  source.addEventListener(
    "refresh",
    ({ lastEventId: eventId }) => {
      if (eventId) lastEventId = eventId;
      dispatchRemoteInvalidation({ full: true });
    },
    { signal: streamSignal },
  );
}

function revalidate() {
  if (revalidateQueued) return;
  revalidateQueued = true;
  queueMicrotask(() => {
    revalidateQueued = false;
    dispatchInvalidation({ full: true });
    ensureSync();
  });
}

function reopen() {
  quietUntil = 0;
  closeSync();
  revalidate();
}

function onHistoryRestore({ detail } = {}) {
  quietUntil = 0;
  if (detail?.cacheMiss) return void ensureSync();
  revalidate();
}

const hasLiveRefreshTarget = () => [...LIVE_REFRESH_IDS].some((id) => document.getElementById(id) !== null);

document.body.addEventListener("htmx:beforeRequest", ({ detail }) => isPost(detail) && armQuiet(), { signal });

document.body.addEventListener(
  "htmx:afterRequest",
  ({ detail }) => detail?.successful && isPost(detail) && armQuiet(),
  { signal },
);

document.body.addEventListener("htmx:beforeSwap", onBeforeSwap, { signal });

document.body.addEventListener("htmx:historyRestore", onHistoryRestore, { signal });

document.addEventListener("close", onDialogClose, { signal, capture: true });

document.addEventListener("visibilitychange", () => document.visibilityState === "visible" && revalidate(), { signal });

window.addEventListener("pagehide", closeSync, { signal });

window.addEventListener("pageshow", ({ persisted }) => persisted && reopen(), { signal });

document.addEventListener("resume", reopen, { signal });

signal.addEventListener("abort", closeSync, { once: true });

if (hasLiveRefreshTarget()) openSync();
