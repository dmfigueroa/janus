import {
  clearReleaseDate,
  expandedWatchedItemIds,
  restoreItemFocus,
  showFormError,
  syncPosterPreview,
} from "@janus/item-edit-fields";
import { connectLazyDialog } from "@janus/lazy-dialog";
import { showNotification } from "@janus/notification";
import { requestElement } from "@janus/request-element";

const GENERIC_SAVE_ERROR = "Failed to save changes. Please try again.";

function actionsTrigger(opener) {
  return (
    opener.closest("[data-item-actions]")?.querySelector("[data-item-actions-trigger]") ?? null
  );
}

function connectItemEditDialog(dialog) {
  let pendingFocus = null;
  const lazyDialog = connectLazyDialog({
    dialog,
    formId: "item-edit-form",
    openSelector: "[data-item-edit-open]",
    guardStaleSwap: true,
    clearOnAbort: true,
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

  document.addEventListener(
    "click",
    (event) => {
      const target = event.target;
      if (!(target instanceof Element) || !target.closest("[data-clear-release-date]")) return;
      event.preventDefault();
      clearReleaseDate(dialog);
    },
    { signal },
  );
  document.addEventListener(
    "input",
    (event) => {
      const target = event.target;
      if (
        target instanceof Element &&
        dialog.contains(target) &&
        target.id === "item-edit-poster"
      ) {
        syncPosterPreview(dialog, target.value);
      }
    },
    { signal },
  );
  document.addEventListener(
    "watchlist-item-saved",
    (event) => {
      const detail = event.detail;
      pendingFocus = {
        itemId: detail?.watchlistItemId != null ? String(detail.watchlistItemId) : null,
        expanded: expandedWatchedItemIds(),
      };
      showNotification(detail?.message || "Changes saved successfully");
      lazyDialog.closeAfterSave();
    },
    { signal },
  );
  const onTransportError = (event) => {
    if (requestElement(event)?.closest("[data-item-edit-open]")) return;
    const form = requestElement(event)?.closest("#item-edit-form");
    if (form && dialog.open) showFormError(form, GENERIC_SAVE_ERROR);
  };
  document.addEventListener("htmx:responseError", onTransportError, { signal });
  document.addEventListener("htmx:sendError", onTransportError, { signal });
}

const itemEditDialogElement = document.getElementById("item-edit-dialog");
if (itemEditDialogElement) connectItemEditDialog(itemEditDialogElement);
