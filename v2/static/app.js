let notificationDismissTimer = 0;

function hideRequestError() {
  document.getElementById("request-error")?.setAttribute("hidden", "");
}

function hideNotification() {
  window.clearTimeout(notificationDismissTimer);
  notificationDismissTimer = 0;
  document.getElementById("notification")?.setAttribute("hidden", "");
}

function showRequestFailure(message) {
  const banner = document.getElementById("request-error");
  if (!banner) return;
  hideNotification();
  banner.textContent = message;
  banner.removeAttribute("hidden");
}

function showResponseError(event) {
  if (event.defaultPrevented) return;
  const message = event.detail?.xhr?.getResponseHeader("x-janus-message");
  showRequestFailure(message || "Request failed. Please try again.");
}

function showSendError(event) {
  if (event.defaultPrevented) return;
  showRequestFailure("Request failed. Please try again.");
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

function scheduleNotificationDismiss(event) {
  const notification = event.target;
  if (!(notification instanceof HTMLElement) || notification.id !== "notification") return;
  window.clearTimeout(notificationDismissTimer);
  if (notification.hidden) return;
  hideRequestError();
  const duration = Number(notification.dataset.dismissMs) || 5000;
  notificationDismissTimer = window.setTimeout(() => {
    notification.hidden = true;
  }, duration);
}

document.addEventListener("htmx:responseError", showResponseError);
document.addEventListener("htmx:sendError", showSendError);
document.addEventListener("htmx:beforeRequest", markCardBusy);
document.addEventListener("htmx:afterRequest", clearCardBusy);
document.addEventListener("htmx:afterRequest", clearRequestErrorOnSuccess);
document.addEventListener("htmx:oobAfterSwap", scheduleNotificationDismiss);
document.addEventListener("watchlist-saved", hideRequestError);
document.addEventListener("watchlist-item-saved", hideRequestError);
document.addEventListener("search-added", hideRequestError);
