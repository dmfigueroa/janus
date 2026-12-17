import { createPageController } from "@janus/page-events";

const { signal } = createPageController();
let source = null;
let streamController = null;
let lastEventId = "";
let revalidateQueued = false;
let refreshWhileEditing = false;

function pageIsEditing() {
  return document.querySelector("dialog[open]") !== null;
}

function dispatchInvalidation(detail) {
  if (pageIsEditing()) {
    refreshWhileEditing = true;
    return;
  }
  document.body.dispatchEvent(new CustomEvent("live-invalidate", { bubbles: true, detail }));
}

function onDialogClose() {
  if (pageIsEditing() || !refreshWhileEditing) return;
  refreshWhileEditing = false;
  document.body.dispatchEvent(
    new CustomEvent("live-invalidate", { bubbles: true, detail: { full: true } }),
  );
}

// EventSource sends Last-Event-ID only when the browser reconnects this same stream.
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

document.addEventListener("close", onDialogClose, { signal, capture: true });
document.addEventListener("visibilitychange", onVisible, { signal });
window.addEventListener("pageshow", onPageShow, { signal });
document.addEventListener("resume", onResume, { signal });
signal.addEventListener(
  "abort",
  () => {
    source?.close();
    streamController?.abort();
  },
  { once: true },
);

openSync();
