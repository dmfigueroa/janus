import { createPageController } from "@janus/page-events";

const menuReturnTargets = new WeakMap();
let expandedWatchedIds = null;
let savedBrowse = null;
const showRequestFailure = (message) => {
  const banner = document.getElementById("request-error");
  if (!banner) return;
  banner.textContent = message;
  banner.removeAttribute("hidden");
};

const header = (xhr, name) => (typeof xhr?.getResponseHeader === "function" ? xhr.getResponseHeader(name) || "" : "");

function guardNonHtmlErrorSwap({ detail }) {
  if (!detail?.isError || !detail.xhr || header(detail.xhr, "content-type").includes("text/html")) return;
  detail.shouldSwap = false;
  showRequestFailure(header(detail.xhr, "x-janus-message") || "Request failed. Please try again.");
}

// HTMX drains one queued callback after htmx:afterRequest; a detached trigger stops the queue early.
function continueDetachedListQueue() {
  const state = document.getElementById("list-requests")?.["htmx-internal-data"];
  while (state?.queuedRequests?.length && !state.xhr) state.queuedRequests.shift()();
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

const triggeredDialog = ({ detail }) => {
  const selector = detail?.value ?? detail;
  const dialog = typeof selector === "string" ? document.querySelector(selector) : null;
  return dialog instanceof HTMLDialogElement ? dialog : null;
};

function handleDialogClose({ target }) {
  if (!(target instanceof HTMLDialogElement)) return;
  if (target.hasAttribute("data-reset-on-close")) {
    target.querySelector("form")?.reset();
    target.querySelectorAll(".form-error").forEach((el) => (el.textContent = ""));
    target.querySelectorAll("[aria-invalid]").forEach((el) => {
      el.removeAttribute("aria-invalid");
      el.removeAttribute("aria-describedby");
    });
  }
  const trigger = menuReturnTargets.get(target);
  menuReturnTargets.delete(target);
  if (trigger instanceof HTMLElement && trigger.isConnected) trigger.focus();
}

async function copyText(button) {
  const status = document.querySelector(button.dataset.copyStatus || "");
  try {
    await navigator.clipboard.writeText(button.dataset.copyText || "");
    if (status) status.textContent = "Watchlist name copied";
    button.classList.add("is-copied");
    window.setTimeout(() => button.classList.remove("is-copied"), 2000);
  } catch {
    if (status) status.textContent = "Could not copy the watchlist name. Please select and copy it manually.";
    button.classList.remove("is-copied");
  }
}

function trackMenuReturn(opener) {
  const dialog = document.getElementById(opener.getAttribute("commandfor") || "");
  const scope = opener.closest("[data-item-actions], [data-watchlist-actions], .watchlist-card");
  const trigger = scope?.querySelector(
    "[data-item-actions-trigger], [data-watchlist-actions-trigger], .card-menu-trigger, .watch-now-menu-btn",
  );
  if (dialog instanceof HTMLDialogElement && trigger instanceof HTMLElement) menuReturnTargets.set(dialog, trigger);
}

function handleDocumentClick({ target }) {
  if (!(target instanceof Element)) return;
  const opener = target.closest('button[command="show-modal"][commandfor]');
  if (opener) trackMenuReturn(opener);
  const copyButton = target.closest("[data-copy-text]");
  if (copyButton instanceof HTMLButtonElement) void copyText(copyButton);
  const clearButton = target.closest("[data-clear-target]");
  const field = clearButton && document.querySelector(clearButton.dataset.clearTarget || "");
  if (field instanceof HTMLInputElement) {
    field.value = "";
    field.focus();
  }
  const run = target.closest("[data-watched-run-collapse]")?.closest("details.watched-run");
  if (run instanceof HTMLDetailsElement) {
    run.open = false;
    run.querySelector(":scope > summary")?.focus?.();
  }
}

const watchedRunItemIds = (group) => {
  const ids = [...group.querySelectorAll("article")].map((row) => row.dataset.itemId);
  return ids.length ? ids : (group.dataset.watchedRunIds || "").split(",").filter(Boolean);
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

function restoreAfterSwap({ detail, target }) {
  if (target.id === "queue-focus" && detail.requestConfig?.elt?.matches(".queue-pick")) {
    target.querySelector("dialog")?.showModal();
  }
  if (savedBrowse) window.scrollTo(0, savedBrowse.scrollY);
  const dialog = detail?.target instanceof Element ? detail.target.closest("dialog[open]") : null;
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
      for (const stack of stacks)
        stack.hidden = !stack.querySelector(".watch-now-picker-name").textContent.toLocaleLowerCase().includes(query);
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
  (event) =>
    event.target instanceof HTMLDialogElement && event.target.querySelector(".htmx-request") && event.preventDefault(),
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

const syncTargetBusy = ({ detail }, busy) => {
  const target = detail?.target;
  if (target instanceof Element && target.hasAttribute("aria-busy")) target.setAttribute("aria-busy", String(busy));
};

document.addEventListener("htmx:beforeRequest", (event) => syncTargetBusy(event, true), { signal });

document.addEventListener("htmx:beforeSwap", guardNonHtmlErrorSwap, { signal });

document.addEventListener("htmx:beforeSwap", captureBeforeSwap, { signal });

document.addEventListener("htmx:afterSwap", restoreAfterSwap, { signal });

document.addEventListener("htmx:afterSettle", restoreAfterSettle, { signal });

document.addEventListener("htmx:sendError", () => showRequestFailure("Request failed. Please try again."), { signal });

document.addEventListener(
  "htmx:afterRequest",
  (event) => {
    syncTargetBusy(event, false);
    if (event.detail?.successful) document.getElementById("request-error")?.setAttribute("hidden", "");
  },
  { signal },
);

document.addEventListener("htmx:afterRequest", () => queueMicrotask(continueDetachedListQueue), { signal });
