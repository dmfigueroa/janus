import { requestElement, showItemNotification } from "@janus/item-edit-fields";

const COPIED = "Watchlist name copied";
const COPY_FAILED = "Could not copy the watchlist name. Please select and copy it manually.";
const FALLBACK_ERROR = "Failed to delete watchlist. Please try again.";

const openerFrom = (event) =>
  requestElement(event)?.closest("[data-watchlist-delete-open]") || null;
const formFrom = (event) => requestElement(event)?.closest("#watchlist-delete-form") || null;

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
  submit.disabled = input.value.trim() !== (form.dataset.watchlistName || "");
}

function setCopyStatus(form, message, copied) {
  const status = form.querySelector("[data-watchlist-delete-copy-status]");
  const button = form.querySelector("[data-watchlist-delete-copy]");
  if (status) status.textContent = message;
  if (button) button.classList.toggle("is-copied", copied);
}

async function copyName(form) {
  try {
    await navigator.clipboard.writeText(form.dataset.watchlistName || "");
    setCopyStatus(form, COPIED, true);
  } catch {
    setCopyStatus(form, COPY_FAILED, false);
  }
}

function handleClick(state, event) {
  const target = event.target instanceof Element ? event.target : null;
  const copyButton = target?.closest("[data-watchlist-delete-copy]");
  if (copyButton) {
    const form = copyButton.closest("#watchlist-delete-form");
    if (form) void copyName(form);
    return;
  }
  const opener = target?.closest("[data-watchlist-delete-open]");
  if (!opener) return;
  state.returnFocus = opener;
  state.opening = true;
  state.activeOpenRequest = null;
}

function handleInput(event) {
  const form =
    event.target instanceof Element ? event.target.closest("#watchlist-delete-form") : null;
  if (form) syncSubmit(form);
}

function handleBeforeRequest(state, event) {
  const opener = openerFrom(event);
  if (opener) {
    state.activeOpenRequest = event.detail?.xhr || opener;
    return;
  }
  const form = formFrom(event);
  if (!form) return;
  setError(form, "");
  setBusy(form, true);
}

function handleBeforeSwap(state, event) {
  const opener = openerFrom(event);
  if (!opener) return;
  const token = event.detail?.xhr || opener;
  if (state.opening && (!state.activeOpenRequest || state.activeOpenRequest === token)) return;
  if (event.detail) event.detail.shouldSwap = false;
  event.preventDefault();
}

function isDialogTarget(dialog, target) {
  return (
    target instanceof Element && (target.id === "watchlist-delete-form" || dialog.contains(target))
  );
}

function handleAfterSwap(dialog, state, event) {
  if (!isDialogTarget(dialog, event.detail?.target)) return;
  const form = dialog.querySelector("#watchlist-delete-form");
  if (form) syncSubmit(form);
  if (state.opening && !dialog.open) {
    state.opening = false;
    state.activeOpenRequest = null;
    dialog.showModal();
  }
  if (dialog.open) dialog.querySelector("[autofocus]")?.focus();
}

function errorMessage(form, xhr) {
  return (
    xhr?.getResponseHeader?.("x-janus-message") || form.dataset.fallbackError || FALLBACK_ERROR
  );
}

function handleResponseError(dialog, state, event) {
  const opener = openerFrom(event);
  if (opener) {
    state.opening = false;
    state.activeOpenRequest = null;
    return;
  }
  const form = formFrom(event);
  if (!form || !dialog.open) return;
  setBusy(form, false);
  document.getElementById("request-error")?.setAttribute("hidden", "");
  setError(form, errorMessage(form, event.detail?.xhr));
}

function handleAfterRequest(event) {
  const form = formFrom(event);
  if (form) setBusy(form, false);
}

function handleDeleted(dialog, state, event) {
  if (dialog.open) dialog.close();
  const message = event.detail?.message;
  if (!message) return;
  state.notificationTimeout = showItemNotification(message, state.notificationTimeout);
}

function handleClose(state) {
  if (state.returnFocus?.isConnected) state.returnFocus.focus();
  state.returnFocus = null;
}

function connectWatchlistDeleteDialog(dialog) {
  const events = new AbortController();
  const { signal } = events;
  const state = {
    returnFocus: null,
    opening: false,
    activeOpenRequest: null,
    notificationTimeout: 0,
  };
  const onTransportError = (event) => handleResponseError(dialog, state, event);

  document.addEventListener("click", (event) => handleClick(state, event), { signal });
  document.addEventListener("input", handleInput, { signal });
  document.addEventListener("watchlist-deleted", (event) => handleDeleted(dialog, state, event), {
    signal,
  });
  document.addEventListener("htmx:beforeRequest", (event) => handleBeforeRequest(state, event), {
    signal,
  });
  document.addEventListener("htmx:beforeSwap", (event) => handleBeforeSwap(state, event), {
    signal,
  });
  document.addEventListener("htmx:afterSwap", (event) => handleAfterSwap(dialog, state, event), {
    signal,
  });
  document.addEventListener("htmx:afterRequest", handleAfterRequest, { signal });
  document.addEventListener("htmx:responseError", onTransportError, { signal });
  document.addEventListener("htmx:sendError", onTransportError, { signal });
  dialog.addEventListener(
    "cancel",
    (event) => {
      if (dialog.querySelector(".htmx-request")) event.preventDefault();
    },
    { signal },
  );
  dialog.addEventListener("close", () => handleClose(state), { signal });
  window.addEventListener(
    "pagehide",
    () => {
      window.clearTimeout(state.notificationTimeout);
      events.abort();
    },
    { once: true },
  );
}

const watchlistDeleteDialog = document.getElementById("watchlist-delete-dialog");
if (watchlistDeleteDialog) connectWatchlistDeleteDialog(watchlistDeleteDialog);
