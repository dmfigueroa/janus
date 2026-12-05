import {
  expandedWatchedItemIds,
  requestElement,
  restoreItemFocus,
  showItemNotification,
} from "@janus/item-edit-fields";
import { connectLazyDialog } from "@janus/lazy-dialog";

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

function actionsTrigger(opener) {
  return (
    opener.closest("[data-item-actions]")?.querySelector("[data-item-actions-trigger]") ?? null
  );
}

function connectItemMoveDialog(dialog) {
  let pendingFocus = null;
  let notificationTimeout = 0;
  const lazyDialog = connectLazyDialog({
    dialog,
    formId: "item-move-form",
    openSelector: "[data-item-move-open]",
    openOnSwap: true,
    containedSwap: false,
    refocusWhileOpen: false,
    focusFromOpener: actionsTrigger,
    isRefreshTarget: (target) => Boolean(target?.matches?.(".watchlist")),
    onRefresh() {
      if (!pendingFocus) return;
      const saved = pendingFocus;
      pendingFocus = null;
      restoreItemFocus(saved.itemId, saved.expanded);
    },
  });
  if (!lazyDialog) return;
  const { signal } = lazyDialog;

  dialog.addEventListener(
    "input",
    (event) => {
      if (event.target.id === "item-move-query") filterDestinations(event.target);
    },
    { signal },
  );
  dialog.addEventListener(
    "change",
    (event) => {
      if (event.target.name === "destinationWatchlistId") selectDestination(event.target);
    },
    { signal },
  );
  dialog.addEventListener(
    "keydown",
    (event) => {
      if (event.key === "Enter" && event.target.id === "item-move-query") event.preventDefault();
    },
    { signal },
  );
  document.addEventListener(
    "htmx:beforeRequest",
    (event) => {
      const form = requestElement(event)?.closest("#item-move-form");
      if (!form) return;
      form.querySelector("#item-move-error").textContent = "";
      form.setAttribute("aria-busy", "true");
    },
    { signal },
  );
  document.addEventListener(
    "htmx:afterRequest",
    (event) => {
      requestElement(event)?.closest("#item-move-form")?.removeAttribute("aria-busy");
    },
    { signal },
  );
  const onTransportError = (event) => {
    const form = requestElement(event)?.closest("#item-move-form");
    if (!form) return;
    document.getElementById("request-error")?.setAttribute("hidden", "");
    form.querySelector("#item-move-error").textContent =
      "Unable to move watchlist items. Please try again.";
  };
  document.addEventListener("htmx:responseError", onTransportError, { signal });
  document.addEventListener("htmx:sendError", onTransportError, { signal });
  document.addEventListener("htmx:timeout", onTransportError, { signal });
  document.addEventListener(
    "watchlist-item-moved",
    (event) => {
      const detail = event.detail;
      pendingFocus = {
        itemId: String(detail.watchlistItemId),
        expanded: expandedWatchedItemIds(),
      };
      dialog.close();
      notificationTimeout = showItemNotification(detail.message, notificationTimeout);
    },
    { signal },
  );
  window.addEventListener("pagehide", () => window.clearTimeout(notificationTimeout), {
    once: true,
  });
}

const itemMoveDialog = document.getElementById("item-move-dialog");
if (itemMoveDialog) connectItemMoveDialog(itemMoveDialog);
