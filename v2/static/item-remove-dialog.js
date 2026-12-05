import {
  expandedWatchedItemIds,
  requestElement,
  showItemNotification,
} from "@janus/item-edit-fields";
import { connectLazyDialog } from "@janus/lazy-dialog";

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

function hideRequestError() {
  document.getElementById("request-error")?.setAttribute("hidden", "");
}

function recoverMissingItem(xhr) {
  if (xhr?.status !== 404) return;
  hideRequestError();
  document.body.dispatchEvent(new CustomEvent("watchlist-item-removed", { bubbles: true }));
}

function showRemoveFailure(dialog, form, xhr) {
  if (!form || !dialog.open) return;
  setFooterBusy(form, false);
  hideRequestError();
  setInlineError(form, formErrorMessage(form, xhr));
}

function onRemoveTransportError(dialog, event) {
  const opener = openerFrom(event);
  if (opener) {
    recoverMissingItem(event.detail?.xhr);
    return;
  }
  showRemoveFailure(dialog, formFrom(event), event.detail?.xhr);
}

function actionsTrigger(opener) {
  return (
    opener.closest("[data-item-actions]")?.querySelector("[data-item-actions-trigger]") ?? null
  );
}

function connectItemRemoveDialog(dialog) {
  let candidateFocusIds = [];
  let pendingFocus = null;
  let notificationTimeout = 0;
  const lazyDialog = connectLazyDialog({
    dialog,
    formId: "item-remove-form",
    openSelector: "[data-item-remove-open]",
    guardStaleSwap: true,
    clearOnAbort: true,
    focusFromOpener: actionsTrigger,
    onOpen(opener) {
      candidateFocusIds = neighborItemIds(opener.dataset.itemRemoveId || "");
    },
    isRefreshTarget: (target) => Boolean(target?.matches?.(".watchlist")),
    onRefresh() {
      if (!pendingFocus) return;
      const saved = pendingFocus;
      pendingFocus = null;
      restoreAfterRemoval(saved.candidates, saved.expanded);
    },
  });
  if (!lazyDialog) return;
  const { signal } = lazyDialog;

  document.addEventListener(
    "watchlist-item-removed",
    (event) => {
      pendingFocus = {
        candidates: candidateFocusIds,
        expanded: expandedWatchedItemIds(),
      };
      const message = event.detail?.message;
      if (message) notificationTimeout = showItemNotification(message, notificationTimeout);
      lazyDialog.closeAfterSave();
    },
    { signal },
  );
  document.addEventListener(
    "htmx:beforeRequest",
    (event) => {
      const form = formFrom(event);
      if (!form || openerFrom(event)) return;
      setInlineError(form, "");
      setFooterBusy(form, true);
    },
    { signal },
  );
  document.addEventListener(
    "htmx:afterRequest",
    (event) => {
      const form = formFrom(event);
      if (form) setFooterBusy(form, false);
    },
    { signal },
  );
  const onTransportError = (event) => onRemoveTransportError(dialog, event);
  document.addEventListener("htmx:responseError", onTransportError, { signal });
  document.addEventListener("htmx:sendError", onTransportError, { signal });
  window.addEventListener("pagehide", () => window.clearTimeout(notificationTimeout), {
    once: true,
  });
}

const itemRemoveDialogElement = document.getElementById("item-remove-dialog");
if (itemRemoveDialogElement) connectItemRemoveDialog(itemRemoveDialogElement);
