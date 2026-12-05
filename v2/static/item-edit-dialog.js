import {
  clearReleaseDate,
  expandedWatchedItemIds,
  requestElement,
  restoreItemFocus,
  showFormError,
  showItemNotification,
  syncPosterPreview,
} from "@janus/item-edit-fields";
import { connectLazyDialog } from "@janus/lazy-dialog";

const GENERIC_SAVE_ERROR = "Failed to save changes. Please try again.";

function actionsTrigger(opener) {
  return (
    opener.closest("[data-item-actions]")?.querySelector("[data-item-actions-trigger]") ?? null
  );
}

function connectItemEditDialog(dialog) {
  let pendingFocus = null;
  let notificationTimeout = 0;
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
      notificationTimeout = showItemNotification(
        detail?.message || "Changes saved successfully",
        notificationTimeout,
      );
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
  window.addEventListener("pagehide", () => window.clearTimeout(notificationTimeout), {
    once: true,
  });
}

const itemEditDialogElement = document.getElementById("item-edit-dialog");
if (itemEditDialogElement) connectItemEditDialog(itemEditDialogElement);
