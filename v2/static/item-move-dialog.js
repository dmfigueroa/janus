import {
  expandedWatchedItemIds,
  requestElement,
  restoreItemFocus,
  showItemNotification,
} from "@janus/item-edit-fields";

function filterDestinations(query) {
  const options = query.form.querySelector(".item-move-options");
  const search = query.value.toLowerCase();
  options.querySelectorAll("[data-move-destination]").forEach((option) => {
    option.hidden = !option.dataset.moveDestination.toLowerCase().includes(search);
  });
  const hasMatches = Boolean(options.querySelector("[data-move-destination]:not([hidden])"));
  options.hidden = !hasMatches;
  query.form.querySelector("#item-move-no-matches").hidden = hasMatches;
}

function selectDestination(input) {
  const custom = input.dataset.custom === "true";
  const position = input.form.querySelector(".item-move-position");
  position.hidden = !custom;
  position.disabled = !custom;
  input.form.querySelector(".item-move-release").hidden = custom;
  input.form.querySelector("[type=submit]").disabled = false;
}

class ItemMoveDialog {
  constructor(dialog) {
    this.dialog = dialog;
    this.events = new AbortController();
    const { signal } = this.events;
    this.notificationTimeout = 0;
    this.returnFocus = null;
    this.pendingFocus = null;

    document.addEventListener("htmx:beforeRequest", this.onRequest, { signal });
    document.addEventListener("htmx:afterRequest", this.onRequestSettled, { signal });
    document.addEventListener("htmx:afterSwap", this.onSwap, { signal });
    document.addEventListener("htmx:responseError", this.onTransportError, { signal });
    document.addEventListener("htmx:sendError", this.onTransportError, { signal });
    document.addEventListener("htmx:timeout", this.onTransportError, { signal });
    document.addEventListener("watchlist-item-moved", this.onMoved, { signal });
    document.addEventListener("htmx:afterSettle", this.onRefreshSettled, { signal });
    dialog.addEventListener("input", this.onInput, { signal });
    dialog.addEventListener("change", this.onChange, { signal });
    dialog.addEventListener("keydown", this.onKeydown, { signal });
    dialog.addEventListener("cancel", this.onCancel, { signal });
    dialog.addEventListener("close", this.onClose, { signal });
    window.addEventListener("pagehide", this.disconnect, { once: true });
  }

  disconnect = () => {
    this.events.abort();
    window.clearTimeout(this.notificationTimeout);
  };

  onInput = ({ target }) => {
    if (target.id === "item-move-query") filterDestinations(target);
  };

  onChange = ({ target }) => {
    if (target.name === "destinationWatchlistId") selectDestination(target);
  };

  onKeydown = (event) => {
    if (event.key === "Enter" && event.target.id === "item-move-query") event.preventDefault();
  };

  onRequest = (event) => {
    const element = requestElement(event);
    const opener = element?.closest("[data-item-move-open]");
    if (opener) {
      this.returnFocus = opener
        .closest("[data-item-actions]")
        ?.querySelector("[data-item-actions-trigger]");
    }
    const form = element?.closest("#item-move-form");
    if (form) {
      form.querySelector("#item-move-error").textContent = "";
      form.setAttribute("aria-busy", "true");
    }
  };

  onRequestSettled = (event) => {
    requestElement(event)?.closest("#item-move-form")?.removeAttribute("aria-busy");
  };

  onSwap = (event) => {
    if (event.detail?.target?.id !== "item-move-form" || this.dialog.open) return;
    this.dialog.showModal();
  };

  onTransportError = (event) => {
    const form = requestElement(event)?.closest("#item-move-form");
    if (!form) return;
    document.getElementById("request-error")?.setAttribute("hidden", "");
    form.querySelector("#item-move-error").textContent =
      "Unable to move watchlist items. Please try again.";
  };

  onMoved = ({ detail }) => {
    this.pendingFocus = {
      itemId: String(detail.watchlistItemId),
      expanded: expandedWatchedItemIds(),
    };
    this.dialog.close();
    this.notificationTimeout = showItemNotification(detail.message, this.notificationTimeout);
  };

  onRefreshSettled = (event) => {
    if (!this.pendingFocus || !event.detail?.target?.matches(".watchlist")) return;
    const { itemId, expanded } = this.pendingFocus;
    this.pendingFocus = null;
    restoreItemFocus(itemId, expanded);
  };

  onCancel = (event) => {
    if (this.dialog.querySelector(".htmx-request")) event.preventDefault();
  };

  onClose = () => {
    this.returnFocus?.focus();
    this.returnFocus = null;
  };
}

const dialog = document.getElementById("item-move-dialog");
if (dialog) new ItemMoveDialog(dialog);
