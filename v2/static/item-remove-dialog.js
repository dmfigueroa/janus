import {
  expandedWatchedItemIds,
  requestElement,
  showItemNotification,
} from "@janus/item-edit-fields";

const FALLBACK_REMOVE_ERROR = "Failed to remove item";

const openerFrom = (event) => requestElement(event)?.closest("[data-item-remove-open]") || null;
const formFrom = (event) => requestElement(event)?.closest("#item-remove-form") || null;

function neighborItemIds(clickedItemId) {
  const ids = [...document.querySelectorAll(".watchlist article[data-item-id]")].map(
    (row) => row.dataset.itemId,
  );
  const index = ids.indexOf(clickedItemId);
  return index === -1 ? ids : [...ids.slice(index + 1), ...ids.slice(0, index).reverse()];
}

function restoreAfterRemoval(candidateIds, expanded) {
  document.querySelectorAll(".watchlist details.watched-run").forEach((group) => {
    group.open = [...group.querySelectorAll("article")].some((row) =>
      expanded.includes(row.dataset.itemId),
    );
  });
  const nextTrigger = candidateIds
    .map((id) => document.querySelector(`[data-item-actions-trigger="${id}"]`))
    .find((trigger) => trigger && !trigger.closest("details:not([open])"));
  const target =
    nextTrigger ||
    document.querySelector(".watchlist #query") ||
    document.querySelector(".watchlist h1");
  target?.focus();
}

function setFooterBusy(form, busy) {
  const footer = form.querySelector("[data-item-remove-footer]");
  if (!footer) return;
  if (busy) footer.setAttribute("aria-busy", "true");
  else footer.removeAttribute("aria-busy");
}

function setInlineError(form, message) {
  const errorEl = form.querySelector("[data-item-remove-error]");
  if (!errorEl) return;
  errorEl.textContent = message;
  errorEl.hidden = !message;
}

function formErrorMessage(form, xhr) {
  return (
    xhr?.getResponseHeader?.("x-janus-message") ||
    form.dataset.fallbackError ||
    FALLBACK_REMOVE_ERROR
  );
}

function isDialogTarget(dialog, target) {
  return target instanceof Element && (target.id === "item-remove-form" || dialog.contains(target));
}

function clearOpenState(state, token) {
  if (state.activeOpenRequest && state.activeOpenRequest !== token) return;
  state.opening = false;
  state.activeOpenRequest = null;
}

function handleClick(state, event) {
  const opener =
    event.target instanceof Element ? event.target.closest("[data-item-remove-open]") : null;
  if (!opener) return;
  state.returnFocus =
    opener.closest("[data-item-actions]")?.querySelector("[data-item-actions-trigger]") || null;
  state.candidateFocusIds = neighborItemIds(opener.dataset.itemRemoveId || "");
  state.opening = true;
  state.activeOpenRequest = null;
}

function handleBeforeRequest(state, event) {
  const opener = openerFrom(event);
  if (opener) {
    state.activeOpenRequest = event.detail?.xhr || opener;
    return;
  }
  const form = formFrom(event);
  if (!form) return;
  setInlineError(form, "");
  setFooterBusy(form, true);
}

function handleBeforeSwap(state, event) {
  const opener = openerFrom(event);
  if (!opener) return;
  const token = event.detail?.xhr || opener;
  if (state.opening && (!state.activeOpenRequest || state.activeOpenRequest === token)) return;
  if (event.detail) event.detail.shouldSwap = false;
  event.preventDefault();
}

function handleAfterSwap(dialog, state, event) {
  if (!isDialogTarget(dialog, event.detail?.target)) return;
  if (state.opening && !dialog.open) {
    clearOpenState(state, state.activeOpenRequest);
    dialog.showModal();
  }
  if (dialog.open) dialog.querySelector("[autofocus]")?.focus();
}

function handleOpenerError(state, opener, xhr) {
  clearOpenState(state, xhr || opener);
  if (xhr?.status !== 404) return;
  document.getElementById("request-error")?.setAttribute("hidden", "");
  document.body.dispatchEvent(new CustomEvent("watchlist-item-removed", { bubbles: true }));
}

function handleTransportError(dialog, state, event) {
  const opener = openerFrom(event);
  if (opener) {
    handleOpenerError(state, opener, event.detail?.xhr);
    return;
  }
  const form = formFrom(event);
  if (!form || !dialog.open) return;
  setFooterBusy(form, false);
  document.getElementById("request-error")?.setAttribute("hidden", "");
  setInlineError(form, formErrorMessage(form, event.detail?.xhr));
}

function handleRemoved(dialog, state, event) {
  state.pendingFocus = {
    candidates: state.candidateFocusIds,
    expanded: expandedWatchedItemIds(),
  };
  if (dialog.open) dialog.close();
  const message = event.detail?.message;
  if (message) {
    state.notificationTimeout = showItemNotification(message, state.notificationTimeout);
  }
}

function handleRefreshSettled(state, event) {
  if (!state.pendingFocus || !event.detail?.target?.matches?.(".watchlist")) return;
  const { candidates, expanded } = state.pendingFocus;
  state.pendingFocus = null;
  restoreAfterRemoval(candidates, expanded);
}

function handleAfterRequest(event) {
  const form = formFrom(event);
  if (form) setFooterBusy(form, false);
}

function handleAbort(state, event) {
  const opener = openerFrom(event);
  if (opener) clearOpenState(state, event.detail?.xhr || opener);
}

function handleClose(state) {
  if (!state.pendingFocus && state.returnFocus?.isConnected) state.returnFocus.focus();
  state.returnFocus = null;
}

function connectItemRemoveDialog(dialog) {
  const events = new AbortController();
  const { signal } = events;
  const state = {
    returnFocus: null,
    candidateFocusIds: [],
    pendingFocus: null,
    opening: false,
    activeOpenRequest: null,
    notificationTimeout: 0,
  };
  const onTransportError = (event) => handleTransportError(dialog, state, event);

  document.addEventListener("click", (event) => handleClick(state, event), { signal });
  document.addEventListener(
    "watchlist-item-removed",
    (event) => handleRemoved(dialog, state, event),
    { signal },
  );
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
  document.addEventListener("htmx:afterSettle", (event) => handleRefreshSettled(state, event), {
    signal,
  });
  document.addEventListener("htmx:responseError", onTransportError, { signal });
  document.addEventListener("htmx:sendError", onTransportError, { signal });
  document.addEventListener("htmx:abort", (event) => handleAbort(state, event), { signal });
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

const itemRemoveDialogElement = document.getElementById("item-remove-dialog");
if (itemRemoveDialogElement) connectItemRemoveDialog(itemRemoveDialogElement);
