import {
  hideRequestError,
  scheduleNotificationDismiss,
  showRequestError,
} from "@janus/notifications";

function showResponseError(event) {
  if (event.defaultPrevented) return;
  const message = event.detail?.xhr?.getResponseHeader("x-janus-message");
  showRequestError(message || "Request failed. Please try again.");
}

function showSendError(event) {
  if (event.defaultPrevented) return;
  showRequestError("Request failed. Please try again.");
}

function clearRequestErrorOnSuccess(event) {
  if (event.detail?.successful) hideRequestError();
}

function cardFromRequest(event) {
  const source = event.detail?.elt;
  if (!(source instanceof Element)) return null;
  return source.closest(".watchlist-card");
}

function markCardBusy(event) {
  const card = cardFromRequest(event);
  if (!(card instanceof HTMLElement)) return;
  card.setAttribute("aria-busy", "true");
}

function clearCardBusy(event) {
  const card = cardFromRequest(event);
  if (!(card instanceof HTMLElement)) return;
  card.removeAttribute("aria-busy");
}

function syncWatchlistFilterToggle(unwatched) {
  const value = unwatched ? "true" : "false";
  document.querySelectorAll(".filter-toggle .filter-button[data-unwatched]").forEach((button) => {
    const active = button.dataset.unwatched === value;
    button.classList.toggle("is-active", active);
    button.setAttribute("aria-pressed", active ? "true" : "false");
  });
  const state = document.getElementById("unwatched-state");
  if (state) state.value = value;
}

document.addEventListener("click", (event) => {
  const target = event.target;
  if (!(target instanceof Element)) return;
  const button = target.closest(".filter-toggle .filter-button[data-unwatched]");
  if (!button) return;
  syncWatchlistFilterToggle(button.dataset.unwatched === "true");
});

function onNotificationSwap(event) {
  const notification = event.target;
  if (!(notification instanceof HTMLElement) || notification.id !== "notification") return;
  scheduleNotificationDismiss(notification);
}

document.addEventListener("htmx:responseError", showResponseError);
document.addEventListener("htmx:sendError", showSendError);
document.addEventListener("htmx:beforeRequest", markCardBusy);
document.addEventListener("htmx:afterRequest", clearCardBusy);
document.addEventListener("htmx:afterRequest", clearRequestErrorOnSuccess);
document.addEventListener("htmx:oobAfterSwap", onNotificationSwap);
