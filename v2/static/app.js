function hideRequestError() {
  document.getElementById("request-error")?.setAttribute("hidden", "");
}

function showRequestFailure(message) {
  const banner = document.getElementById("request-error");
  if (!banner) return;
  banner.textContent = message;
  banner.removeAttribute("hidden");
}

function showResponseError(event) {
  const message = event.detail?.xhr?.getResponseHeader("x-janus-message");
  showRequestFailure(message || "Request failed. Please try again.");
}

function showSendError() {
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

const htmxInternalData = "htmx-internal-data";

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
  image.dataset.broken = "";
}

function handleBrokenImage(event) {
  if (event.target instanceof HTMLImageElement) {
    markImageBroken(event.target);
  }
}

function sweepBrokenImages() {
  document.querySelectorAll("img").forEach((image) => {
    if (image.getAttribute("src") && image.complete && image.naturalWidth === 0) {
      markImageBroken(image);
    }
  });
}

sweepBrokenImages();
document.addEventListener("error", handleBrokenImage, true);
document.addEventListener("htmx:responseError", showResponseError);
document.addEventListener("htmx:sendError", showSendError);
document.addEventListener("htmx:beforeRequest", markCardBusy);
document.addEventListener("htmx:afterRequest", clearCardBusy);
document.addEventListener("htmx:afterRequest", clearRequestErrorOnSuccess);
document.addEventListener("htmx:afterRequest", scheduleDetachedListQueue);
