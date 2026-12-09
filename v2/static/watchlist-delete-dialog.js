import { connectLazyDialog } from "@janus/lazy-dialog";
import { showNotification } from "@janus/notification";
import { requestElement } from "@janus/request-element";

const COPIED = "Watchlist name copied";
const COPY_FAILED = "Could not copy the watchlist name. Please select and copy it manually.";
const FALLBACK_ERROR = "Failed to delete watchlist. Please try again.";
const COPY_RESET_MS = 2000;

let copyResetTimer = 0;

const openerFrom = (event) =>
  requestElement(event)?.closest("[data-watchlist-delete-open]") || null;
const formFrom = (event) => requestElement(event)?.closest("#watchlist-delete-form") || null;

function actionsTrigger(opener) {
  return (
    opener.closest("[data-watchlist-actions]")?.querySelector("[data-watchlist-actions-trigger]") ??
    opener
  );
}

function setBusy(form, busy) {
  const footer = form.querySelector("[data-watchlist-delete-footer]");
  if (!footer) return;
  if (busy) footer.setAttribute("aria-busy", "true");
  else footer.removeAttribute("aria-busy");
}

function setError(form, message) {
  const errorEl = form.querySelector("[data-watchlist-delete-error]");
  if (!errorEl) return;
  errorEl.textContent = message;
  errorEl.hidden = !message;
}

function syncSubmit(form) {
  const input = form.querySelector("[data-watchlist-delete-confirm]");
  const submit = form.querySelector("[data-watchlist-delete-submit]");
  if (!input || !submit) return;
  submit.disabled = input.value.trim() !== (form.dataset.watchlistName || "").trim();
}

function clearCopyReset() {
  window.clearTimeout(copyResetTimer);
  copyResetTimer = 0;
}

function setCopyStatus(form, message, copied) {
  clearCopyReset();
  const status = form.querySelector("[data-watchlist-delete-copy-status]");
  const button = form.querySelector("[data-watchlist-delete-copy]");
  if (status) status.textContent = message;
  if (button) button.classList.toggle("is-copied", copied);
  if (copied && button) {
    copyResetTimer = window.setTimeout(() => {
      copyResetTimer = 0;
      button.classList.remove("is-copied");
    }, COPY_RESET_MS);
  }
}

async function copyName(form) {
  try {
    await navigator.clipboard.writeText(form.dataset.watchlistName || "");
    setCopyStatus(form, COPIED, true);
  } catch {
    setCopyStatus(form, COPY_FAILED, false);
  }
}

function errorMessage(form, xhr) {
  return (
    xhr?.getResponseHeader?.("x-janus-message") || form.dataset.fallbackError || FALLBACK_ERROR
  );
}

function connectWatchlistDeleteDialog(dialog) {
  const lazyDialog = connectLazyDialog({
    dialog,
    formId: "watchlist-delete-form",
    openSelector: "[data-watchlist-delete-open]",
    guardStaleSwap: true,
    openerError: "any",
    focusFromOpener: actionsTrigger,
  });
  if (!lazyDialog) return;
  const { signal } = lazyDialog;

  document.addEventListener(
    "click",
    (event) => {
      const target = event.target instanceof Element ? event.target : null;
      const copyButton = target?.closest("[data-watchlist-delete-copy]");
      const form = copyButton?.closest("#watchlist-delete-form");
      if (form) void copyName(form);
    },
    { signal },
  );
  document.addEventListener(
    "input",
    (event) => {
      const form =
        event.target instanceof Element ? event.target.closest("#watchlist-delete-form") : null;
      if (form) syncSubmit(form);
    },
    { signal },
  );
  document.addEventListener(
    "htmx:afterSwap",
    () => {
      const form = dialog.querySelector("#watchlist-delete-form");
      if (form) syncSubmit(form);
    },
    { signal },
  );
  document.addEventListener(
    "watchlist-deleted",
    (event) => {
      const message = event.detail?.message;
      if (message) showNotification(message);
      if (dialog.open) dialog.close();
    },
    { signal },
  );
  document.addEventListener(
    "htmx:beforeRequest",
    (event) => {
      const form = formFrom(event);
      if (!form || openerFrom(event)) return;
      setError(form, "");
      setBusy(form, true);
    },
    { signal },
  );
  document.addEventListener(
    "htmx:afterRequest",
    (event) => {
      const form = formFrom(event);
      if (form) setBusy(form, false);
    },
    { signal },
  );
  const onTransportError = (event) => {
    if (openerFrom(event)) return;
    const form = formFrom(event);
    if (!form || !dialog.open) return;
    setBusy(form, false);
    document.getElementById("request-error")?.setAttribute("hidden", "");
    setError(form, errorMessage(form, event.detail?.xhr));
  };
  document.addEventListener("htmx:responseError", onTransportError, { signal });
  document.addEventListener("htmx:sendError", onTransportError, { signal });
  dialog.addEventListener("close", clearCopyReset, { signal });
  window.addEventListener("pagehide", clearCopyReset, { signal });
}

const watchlistDeleteDialog = document.getElementById("watchlist-delete-dialog");
if (watchlistDeleteDialog) connectWatchlistDeleteDialog(watchlistDeleteDialog);
