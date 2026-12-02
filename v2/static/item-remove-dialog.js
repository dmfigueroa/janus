import {
  expandedWatchedItemIds,
  requestElement,
  showItemNotification,
} from "@janus/item-edit-fields";

const FALLBACK_REMOVE_ERROR = "Failed to remove item";

function neighborItemIds(clickedItemId) {
  const ids = [...document.querySelectorAll(".watchlist article[data-item-id]")].map(
    (row) => row.dataset.itemId,
  );
  const index = ids.indexOf(clickedItemId);
  if (index === -1) return ids;
  return [...ids.slice(index + 1), ...ids.slice(0, index).reverse()];
}

function restoreAfterRemoval(candidateIds, expanded) {
  document.querySelectorAll(".watchlist details.watched-run").forEach((group) => {
    group.open = [...group.querySelectorAll("article")].some((row) =>
      expanded.includes(row.dataset.itemId),
    );
  });
  for (const id of candidateIds) {
    const trigger = document.querySelector(`[data-item-actions-trigger="${id}"]`);
    if (trigger && !trigger.closest("details:not([open])")) {
      trigger.focus();
      return;
    }
  }
  const fallback =
    document.querySelector(".watchlist #query") || document.querySelector(".watchlist h1");
  fallback?.focus();
}

function setFooterBusy(form, busy) {
  const footer = form.querySelector("[data-item-remove-footer]");
  if (!footer) return;
  footer.toggleAttribute("aria-busy", busy);
  if (busy) footer.setAttribute("aria-busy", "true");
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

class ItemRemoveDialog {
  #events = new AbortController();
  #returnFocus = null;
  #candidateFocusIds = [];
  #pendingFocus = null;
  #opening = false;
  #activeOpenRequest = null;
  #notificationTimeout = 0;

  constructor(dialog) {
    this.dialog = dialog;
  }

  connect() {
    const { signal } = this.#events;
    document.addEventListener("click", this.#onClick, { signal });
    document.addEventListener("watchlist-item-removed", this.#onRemoved, { signal });
    document.addEventListener("htmx:beforeRequest", this.#onRequest, { signal });
    document.addEventListener("htmx:beforeSwap", this.#onBeforeSwap, { signal });
    document.addEventListener("htmx:afterSwap", this.#onSwap, { signal });
    document.addEventListener("htmx:afterRequest", this.#onAfterRequest, { signal });
    document.addEventListener("htmx:afterSettle", this.#onRefreshSettled, { signal });
    document.addEventListener("htmx:responseError", this.#onTransportError, { signal });
    document.addEventListener("htmx:sendError", this.#onTransportError, { signal });
    document.addEventListener("htmx:abort", this.#onAbort, { signal });
    this.dialog.addEventListener("cancel", this.#onCancel, { signal });
    this.dialog.addEventListener("close", this.#onClose, { signal });
    window.addEventListener("pagehide", this.#disconnect, { once: true });
  }

  #disconnect = () => {
    window.clearTimeout(this.#notificationTimeout);
    this.#events.abort();
  };

  #clearOpenState(token) {
    if (!this.#activeOpenRequest || this.#activeOpenRequest === token) {
      this.#opening = false;
      this.#activeOpenRequest = null;
    }
  }

  #onClick = (event) => {
    const target = event.target;
    const opener = target instanceof Element ? target.closest("[data-item-remove-open]") : null;
    if (!opener) return;
    this.#returnFocus =
      opener.closest("[data-item-actions]")?.querySelector("[data-item-actions-trigger]") || null;
    this.#candidateFocusIds = neighborItemIds(opener.dataset.itemRemoveId || "");
    this.#opening = true;
    this.#activeOpenRequest = null;
  };

  #onRequest = (event) => {
    const opener = this.#openerFrom(event);
    if (opener) {
      this.#activeOpenRequest = event.detail?.xhr || opener;
      return;
    }
    const form = this.#formFrom(event);
    if (!form) return;
    setInlineError(form, "");
    setFooterBusy(form, true);
  };

  #onBeforeSwap = (event) => {
    const opener = this.#openerFrom(event);
    if (!opener) return;
    const token = event.detail?.xhr || opener;
    if (this.#opening && (!this.#activeOpenRequest || this.#activeOpenRequest === token)) return;
    if (event.detail) event.detail.shouldSwap = false;
    event.preventDefault();
  };

  #isDialogTarget(target) {
    return (
      target instanceof Element &&
      (target.id === "item-remove-form" || this.dialog.contains(target))
    );
  }

  #onSwap = (event) => {
    if (!this.#isDialogTarget(event.detail?.target)) return;
    if (this.#opening && !this.dialog.open) {
      this.#clearOpenState(this.#activeOpenRequest);
      this.dialog.showModal();
    }
    if (this.dialog.open) this.dialog.querySelector("[autofocus]")?.focus();
  };

  #onAfterRequest = (event) => {
    const form = this.#formFrom(event);
    if (form) setFooterBusy(form, false);
  };

  #onOpenerError(opener, xhr) {
    this.#clearOpenState(xhr || opener);
    if (xhr?.status !== 404) return;
    document.getElementById("request-error")?.setAttribute("hidden", "");
    document.body.dispatchEvent(new CustomEvent("watchlist-item-removed", { bubbles: true }));
  }

  #onTransportError = (event) => {
    const opener = this.#openerFrom(event);
    if (opener) {
      this.#onOpenerError(opener, event.detail?.xhr);
      return;
    }
    const form = this.#formFrom(event);
    if (!form || !this.dialog.open) return;
    setFooterBusy(form, false);
    document.getElementById("request-error")?.setAttribute("hidden", "");
    setInlineError(form, formErrorMessage(form, event.detail?.xhr));
  };

  #onAbort = (event) => {
    const opener = this.#openerFrom(event);
    if (opener) this.#clearOpenState(event.detail?.xhr || opener);
  };

  #onRemoved = (event) => {
    this.#pendingFocus = {
      candidates: this.#candidateFocusIds,
      expanded: expandedWatchedItemIds(),
    };
    if (this.dialog.open) this.dialog.close();
    const message = event.detail?.message;
    if (message) {
      this.#notificationTimeout = showItemNotification(message, this.#notificationTimeout);
    }
  };

  #onRefreshSettled = (event) => {
    if (!this.#pendingFocus || !event.detail?.target?.matches?.(".watchlist")) return;
    const { candidates, expanded } = this.#pendingFocus;
    this.#pendingFocus = null;
    restoreAfterRemoval(candidates, expanded);
  };

  #onCancel = (event) => {
    if (this.dialog.querySelector(".htmx-request")) event.preventDefault();
  };

  #onClose = () => {
    if (!this.#pendingFocus && this.#returnFocus?.isConnected) this.#returnFocus.focus();
    this.#returnFocus = null;
  };

  #openerFrom = (event) => requestElement(event)?.closest("[data-item-remove-open]") || null;
  #formFrom = (event) => requestElement(event)?.closest("#item-remove-form") || null;
}

const itemRemoveDialogElement = document.getElementById("item-remove-dialog");
if (itemRemoveDialogElement) new ItemRemoveDialog(itemRemoveDialogElement).connect();
