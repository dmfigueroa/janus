import { createPageController } from "@janus/page-events";

const COPY_RESET_MS = 2000;
const htmxInternalData = "htmx-internal-data";
const menuReturnTargets = new WeakMap();
let expandedWatchedIds = null;

function hideRequestError() {
  document.getElementById("request-error")?.setAttribute("hidden", "");
}

function showRequestFailure(message) {
  const banner = document.getElementById("request-error");
  if (!banner) return;
  banner.textContent = message;
  banner.removeAttribute("hidden");
}

function responseHeader(xhr, name) {
  return typeof xhr?.getResponseHeader === "function" ? xhr.getResponseHeader(name) || "" : "";
}

function guardNonHtmlErrorSwap(event) {
  const detail = event.detail;
  if (!detail?.isError || !detail.xhr) return;
  if (responseHeader(detail.xhr, "content-type").includes("text/html")) return;
  detail.shouldSwap = false;
  showRequestFailure(
    responseHeader(detail.xhr, "x-janus-message") || "Request failed. Please try again.",
  );
}

function showSendError() {
  showRequestFailure("Request failed. Please try again.");
}

function clearRequestErrorOnSuccess(event) {
  if (event.detail?.successful) hideRequestError();
}

// HTMX drains one queued callback after htmx:afterRequest, and a callback whose
// trigger left the document returns before the rest of that queue runs.
function continueDetachedListQueue() {
  const state = document.getElementById("list-requests")?.[htmxInternalData];
  const queuedRequests = state?.queuedRequests;
  if (!queuedRequests) return;
  while (!state.xhr && queuedRequests.length > 0) {
    const nextRequest = queuedRequests.shift();
    nextRequest();
  }
}

function scheduleDetachedListQueue() {
  queueMicrotask(continueDetachedListQueue);
}

function markImageBroken(image) {
  const episodeCover = image.closest(".cover-episode");
  if (episodeCover) {
    episodeCover.hidden = true;
    return;
  }
  const previewWrap = image.closest("[data-poster-preview-wrap]");
  if (previewWrap) {
    previewWrap.hidden = true;
    return;
  }
  if (image.matches(".cover-image, .poster, .item-move-preview img")) {
    image.hidden = true;
    image
      .closest(".poster-frame, .card-cover, .item-move-preview")
      ?.classList.add("is-broken-image");
  }
}

function handleBrokenImage(event) {
  if (event.target instanceof HTMLImageElement) markImageBroken(event.target);
}

function sweepBrokenImages() {
  document.querySelectorAll("img").forEach((image) => {
    if (image.getAttribute("src") && image.complete && image.naturalWidth === 0) {
      markImageBroken(image);
    }
  });
}

function triggeredDialog(event) {
  const selector = event.detail?.value ?? event.detail;
  const dialog = typeof selector === "string" ? document.querySelector(selector) : null;
  return dialog instanceof HTMLDialogElement ? dialog : null;
}

function closeTriggeredDialog(event) {
  const dialog = triggeredDialog(event);
  if (dialog?.open) dialog.close();
}

function openTriggeredDialog(event) {
  const dialog = triggeredDialog(event);
  if (dialog && !dialog.open) dialog.showModal();
}

function blockCancelWhileRequesting(event) {
  const dialog = event.target;
  if (dialog instanceof HTMLDialogElement && dialog.querySelector(".htmx-request")) {
    event.preventDefault();
  }
}

function resetDialogForm(dialog) {
  dialog.querySelector("form")?.reset();
  dialog.querySelectorAll(".form-error").forEach((el) => {
    el.textContent = "";
  });
  dialog.querySelectorAll("[aria-invalid]").forEach((el) => {
    el.removeAttribute("aria-invalid");
    el.removeAttribute("aria-describedby");
  });
}

function handleDialogClose(event) {
  const dialog = event.target;
  if (!(dialog instanceof HTMLDialogElement)) return;
  if (dialog.hasAttribute("data-reset-on-close")) resetDialogForm(dialog);
  const trigger = menuReturnTargets.get(dialog);
  menuReturnTargets.delete(dialog);
  if (trigger instanceof HTMLElement && trigger.isConnected) trigger.focus();
}

function rememberMenuTrigger(button) {
  const dialogId = button.getAttribute("commandfor");
  const dialog = dialogId ? document.getElementById(dialogId) : null;
  if (!(dialog instanceof HTMLDialogElement)) return;
  const menu = button.closest("[data-item-actions], [data-watchlist-actions]");
  const trigger = menu?.querySelector(
    "[data-item-actions-trigger], [data-watchlist-actions-trigger]",
  );
  if (trigger instanceof HTMLElement) menuReturnTargets.set(dialog, trigger);
}

async function copyText(button) {
  const status = document.querySelector(button.dataset.copyStatus || "");
  try {
    await navigator.clipboard.writeText(button.dataset.copyText || "");
    if (status) status.textContent = "Watchlist name copied";
    button.classList.add("is-copied");
    window.setTimeout(() => button.classList.remove("is-copied"), COPY_RESET_MS);
  } catch {
    if (status) {
      status.textContent = "Could not copy the watchlist name. Please select and copy it manually.";
    }
    button.classList.remove("is-copied");
  }
}

function handleDocumentClick(event) {
  const target = event.target instanceof Element ? event.target : null;
  if (!target) return;
  const opener = target.closest('button[command="show-modal"][commandfor]');
  if (opener) rememberMenuTrigger(opener);
  const copyButton = target.closest("[data-copy-text]");
  if (copyButton instanceof HTMLButtonElement) void copyText(copyButton);
  const clearButton = target.closest("[data-clear-target]");
  if (clearButton instanceof HTMLElement) {
    const field = document.querySelector(clearButton.dataset.clearTarget || "");
    if (field instanceof HTMLInputElement) {
      field.value = "";
      field.focus();
    }
  }
}

function watchedRunItemIds(group) {
  const articleIds = [...group.querySelectorAll("article")].map((row) => row.dataset.itemId);
  if (articleIds.length > 0) return articleIds;
  return (group.dataset.watchedRunIds || "").split(",").filter(Boolean);
}

function captureExpandedRuns(event) {
  const target = event.detail?.target;
  if (!(target instanceof Element) || !target.matches(".watchlist")) return;
  expandedWatchedIds = [...target.querySelectorAll("details.watched-run[open]")].flatMap(
    watchedRunItemIds,
  );
}

function restoreAfterSwap(event) {
  const target = event.detail?.target;
  if (!(target instanceof Element)) return;
  const dialog = target.closest("dialog[open]");
  if (dialog) {
    const focusTarget =
      dialog.querySelector('[aria-invalid="true"]') ?? dialog.querySelector("[autofocus]");
    if (focusTarget instanceof HTMLElement) focusTarget.focus();
  }
}

function restoreExpandedRuns(event) {
  const target = event.detail?.target;
  if (!expandedWatchedIds || !(target instanceof Element) || !target.matches(".watchlist")) return;
  const ids = expandedWatchedIds;
  expandedWatchedIds = null;
  document.querySelectorAll(".watchlist details.watched-run").forEach((group) => {
    if (watchedRunItemIds(group).some((id) => ids.includes(id))) group.open = true;
  });
}

const { signal } = createPageController();

sweepBrokenImages();
document.addEventListener("error", handleBrokenImage, { capture: true, signal });
document.addEventListener("click", handleDocumentClick, { signal });
document.addEventListener("cancel", blockCancelWhileRequesting, { capture: true, signal });
document.addEventListener("close", handleDialogClose, { capture: true, signal });
document.addEventListener("dialog-close", closeTriggeredDialog, { signal });
document.addEventListener("dialog-open", openTriggeredDialog, { signal });
document.addEventListener("htmx:beforeSwap", guardNonHtmlErrorSwap, { signal });
document.addEventListener("htmx:beforeSwap", captureExpandedRuns, { signal });
document.addEventListener("htmx:afterSwap", restoreAfterSwap, { signal });
document.addEventListener("htmx:afterSettle", restoreExpandedRuns, { signal });
document.addEventListener("htmx:sendError", showSendError, { signal });
document.addEventListener("htmx:afterRequest", clearRequestErrorOnSuccess, { signal });
document.addEventListener("htmx:afterRequest", scheduleDetachedListQueue, { signal });
