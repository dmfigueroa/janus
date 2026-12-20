import { createPageController } from "@janus/page-events";

const COPY_RESET_MS = 2000;
const menuReturnTargets = new WeakMap();
let expandedWatchedIds = null;
let savedBrowse = null;

const requestError = () => document.getElementById("request-error");
const showRequestFailure = (message) => {
  const banner = requestError();
  if (!banner) return;
  banner.textContent = message;
  banner.removeAttribute("hidden");
};
const responseHeader = (xhr, name) =>
  typeof xhr?.getResponseHeader === "function" ? xhr.getResponseHeader(name) || "" : "";

function guardNonHtmlErrorSwap({ detail }) {
  if (!detail?.isError || !detail.xhr) return;
  if (responseHeader(detail.xhr, "content-type").includes("text/html")) return;
  detail.shouldSwap = false;
  showRequestFailure(responseHeader(detail.xhr, "x-janus-message") || "Request failed. Please try again.");
}

// HTMX drains one queued callback after htmx:afterRequest, and a callback whose
// trigger left the document returns before the rest of that queue runs.
function continueDetachedListQueue() {
  const state = document.getElementById("list-requests")?.["htmx-internal-data"];
  while (state?.queuedRequests && !state.xhr && state.queuedRequests.length > 0) {
    state.queuedRequests.shift()();
  }
}

function handleBrokenImage({ target }) {
  if (!(target instanceof HTMLImageElement)) return;
  const wrap = target.closest(".cover-episode, [data-poster-preview-wrap]");
  if (wrap) return void (wrap.hidden = true);
  if (!target.matches(".cover-image, .poster, .item-move-preview img")) return;
  target.hidden = true;
  target.closest("article.has-poster")?.classList.remove("has-poster");
  target.closest(".poster-frame, .card-cover, .item-move-preview")?.classList.add("is-broken-image");
}

function triggeredDialog({ detail }) {
  const selector = detail?.value ?? detail;
  const dialog = typeof selector === "string" ? document.querySelector(selector) : null;
  return dialog instanceof HTMLDialogElement ? dialog : null;
}

function resetDialogForm(dialog) {
  dialog.querySelector("form")?.reset();
  dialog.querySelectorAll(".form-error").forEach((el) => (el.textContent = ""));
  dialog.querySelectorAll("[aria-invalid]").forEach((el) => {
    el.removeAttribute("aria-invalid");
    el.removeAttribute("aria-describedby");
  });
}

function handleDialogClose({ target }) {
  if (!(target instanceof HTMLDialogElement)) return;
  if (target.hasAttribute("data-reset-on-close")) resetDialogForm(target);
  const trigger = menuReturnTargets.get(target);
  menuReturnTargets.delete(target);
  if (trigger instanceof HTMLElement && trigger.isConnected) trigger.focus();
}

function rememberMenuTrigger(button) {
  const dialog = document.getElementById(button.getAttribute("commandfor") || "");
  if (!(dialog instanceof HTMLDialogElement)) return;
  const trigger = button
    .closest("[data-item-actions], [data-watchlist-actions]")
    ?.querySelector("[data-item-actions-trigger], [data-watchlist-actions-trigger]");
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

function handleDocumentClick({ target }) {
  if (!(target instanceof Element)) return;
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
  const run = target.closest("[data-watched-run-collapse]")?.closest("details.watched-run");
  if (run instanceof HTMLDetailsElement) {
    run.open = false;
    const summary = run.querySelector(":scope > summary");
    if (summary instanceof HTMLElement) summary.focus();
  }
}

const watchedRunItemIds = (group) => {
  const articleIds = [...group.querySelectorAll("article")].map((row) => row.dataset.itemId);
  return articleIds.length > 0 ? articleIds : (group.dataset.watchedRunIds || "").split(",").filter(Boolean);
};

function captureBeforeSwap({ detail }) {
  const target = detail?.target;
  if (!(target instanceof Element)) return;
  if (target.matches(".watchlist")) {
    expandedWatchedIds = [...target.querySelectorAll("details.watched-run[open]")].flatMap(watchedRunItemIds);
  } else if (detail.shouldSwap !== false && target.id === "watchlist-browse") {
    savedBrowse =
      detail.elt?.id === "watchlist-search"
        ? null
        : {
            scrollY: window.scrollY,
            open: [...target.querySelectorAll("details.watchlist-section[open]")].map(({ id }) => id),
          };
  }
}

const openReel = ({ detail, target }) =>
  target.id === "queue-focus" &&
  detail.requestConfig?.elt?.matches(".queue-pick") &&
  target.querySelector("dialog")?.showModal();

function restoreAfterSwap(event) {
  openReel(event);
  if (savedBrowse) window.scrollTo(0, savedBrowse.scrollY);
  const swapTarget = event.detail?.target;
  const dialog = swapTarget instanceof Element ? swapTarget.closest("dialog[open]") : null;
  const focusTarget = dialog?.querySelector('[aria-invalid="true"], [autofocus]');
  if (focusTarget instanceof HTMLElement) focusTarget.focus();
}

function restoreAfterSettle({ detail }) {
  if (savedBrowse) {
    const { scrollY, open } = savedBrowse;
    savedBrowse = null;
    for (const id of open) {
      const section = document.getElementById(id);
      if (section instanceof HTMLDetailsElement) section.open = true;
    }
    window.scrollTo(0, scrollY);
  }
  if (!expandedWatchedIds || !(detail?.target instanceof Element) || !detail.target.matches(".watchlist")) return;
  const ids = expandedWatchedIds;
  expandedWatchedIds = null;
  document.querySelectorAll(".watchlist details.watched-run").forEach((group) => {
    if (watchedRunItemIds(group).some((id) => ids.includes(id))) group.open = true;
  });
}

class LineupPicker extends HTMLElement {
  #events;
  connectedCallback() {
    this.#events = new AbortController();
    const field = this.querySelector("input");
    const stacks = [...this.querySelectorAll("[data-watch-now-pick]")];
    const empty = this.querySelector('[role="status"]');
    const filter = () => {
      const query = field.value.trim().toLocaleLowerCase();
      for (const stack of stacks) {
        stack.hidden = !stack.querySelector(".watch-now-picker-name").textContent.toLocaleLowerCase().includes(query);
      }
      empty.hidden = stacks.some((stack) => !stack.hidden);
    };
    field.addEventListener("input", filter, { signal: this.#events.signal });
    filter();
  }
  disconnectedCallback() {
    this.#events.abort();
  }
}
customElements.define("lineup-picker", LineupPicker);

const { signal } = createPageController();
document.addEventListener("error", handleBrokenImage, { capture: true, signal });
document.addEventListener("click", handleDocumentClick, { signal });
document.addEventListener(
  "cancel",
  (event) => {
    if (event.target instanceof HTMLDialogElement && event.target.querySelector(".htmx-request")) {
      event.preventDefault();
    }
  },
  { capture: true, signal },
);
document.addEventListener("close", handleDialogClose, { capture: true, signal });
document.addEventListener("dialog-close", (event) => triggeredDialog(event)?.close(), { signal });
document.addEventListener(
  "dialog-open",
  (event) => {
    const dialog = triggeredDialog(event);
    if (dialog && !dialog.open) dialog.showModal();
  },
  { signal },
);
document.addEventListener("htmx:beforeSwap", guardNonHtmlErrorSwap, { signal });
document.addEventListener("htmx:beforeSwap", captureBeforeSwap, { signal });
document.addEventListener("htmx:afterSwap", restoreAfterSwap, { signal });
document.addEventListener("htmx:afterSettle", restoreAfterSettle, { signal });
document.addEventListener("htmx:sendError", () => showRequestFailure("Request failed. Please try again."), { signal });
document.addEventListener(
  "htmx:afterRequest",
  ({ detail }) => detail?.successful && requestError()?.setAttribute("hidden", ""),
  { signal },
);
document.addEventListener("htmx:afterRequest", () => queueMicrotask(continueDetachedListQueue), {
  signal,
});
