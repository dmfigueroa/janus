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
document.addEventListener("htmx:beforeSwap", guardNonHtmlErrorSwap);
document.addEventListener("htmx:sendError", showSendError);
document.addEventListener("htmx:afterRequest", clearRequestErrorOnSuccess);
document.addEventListener("htmx:afterRequest", scheduleDetachedListQueue);
