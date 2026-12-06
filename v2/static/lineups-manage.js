const GENERIC_LINEUP_ERROR = "Could not save lineup changes. Please try again.";
const ARROW_OFFSETS = { ArrowUp: -1, ArrowDown: 1 };
const FOCUS_SELECTORS = {
  up: '[data-lineup-move="-1"]:not(:disabled), [data-lineup-move="1"]:not(:disabled), [data-lineup-drag-handle]',
  down: '[data-lineup-move="1"]:not(:disabled), [data-lineup-move="-1"]:not(:disabled), [data-lineup-drag-handle]',
  handle: "[data-lineup-drag-handle]",
};

function dispatchHtmx(source, trigger, values) {
  if (values) source.setAttribute("hx-vals", JSON.stringify(values));
  return new Promise((resolve, reject) => {
    source.addEventListener(
      "htmx:afterRequest",
      (event) => {
        if (values) source.removeAttribute("hx-vals");
        if (event.detail?.successful) return resolve();
        reject(
          new Error(
            event.detail?.xhr?.getResponseHeader("x-janus-message") || GENERIC_LINEUP_ERROR,
          ),
        );
      },
      { once: true },
    );
    source.dispatchEvent(new CustomEvent(trigger, { bubbles: true }));
  });
}

function createSortable(list, onDrop) {
  if (!list || typeof window.Sortable !== "function") return null;
  const reduced = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
  return window.Sortable.create(list, {
    animation: reduced ? 0 : 150,
    easing: "cubic-bezier(0.23, 1, 0.32, 1)",
    handle: ".lineup-drag-handle",
    draggable: "li[data-lineup-ref]",
    delay: 180,
    delayOnTouchOnly: true,
    touchStartThreshold: 5,
    onEnd: ({ oldIndex, newIndex, item }) => {
      if (oldIndex !== newIndex && newIndex != null) onDrop(item, newIndex);
    },
  });
}

class LineupReorder extends HTMLElement {
  #events = null;
  #busy = false;
  #sortable = null;
  #grabbed = null;
  #grabOrigin = [];
  #pendingFocus = null;

  connectedCallback() {
    this.#events = new AbortController();
    const { signal } = this.#events;
    this.addEventListener("click", (event) => this.handleClick(event), { signal });
    this.addEventListener("keydown", (event) => this.handleKeydown(event), { signal });
    document.addEventListener("htmx:afterSwap", (event) => this.handleAfterSwap(event), { signal });
    this.initSortable();
  }

  disconnectedCallback() {
    this.#events?.abort();
    this.#events = null;
    this.#sortable?.destroy();
    this.#sortable = null;
  }

  items() {
    return [...this.querySelectorAll("li[data-lineup-ref]")];
  }

  initSortable() {
    this.#sortable?.destroy();
    this.#sortable = createSortable(this.querySelector("#lineups-list"), (item, index) => {
      this.saveOrder(item, index, this.items().length, "handle");
    });
  }

  handleAfterSwap(event) {
    const target = event.detail?.target;
    if (!(target instanceof Element)) return;
    if (target !== this && target.id !== "lineups-list" && !this.contains(target)) return;
    this.initSortable();
    this.restoreFocus();
  }

  handleClick(event) {
    const button =
      event.target instanceof Element ? event.target.closest("[data-lineup-move]") : null;
    const item = button?.closest("li[data-lineup-ref]");
    if (!button || !item || this.#busy) return;
    const offset = Number(button.dataset.lineupMove);
    if (Number.isFinite(offset)) this.stepItem(item, offset, offset < 0 ? "up" : "down", true);
  }

  handleKeydown(event) {
    if (this.#busy || !(event.target instanceof Element)) return;
    const handle = event.target.closest("[data-lineup-drag-handle]");
    const item = handle?.closest("li[data-lineup-ref]");
    if (!handle || !item) return;
    this.dispatchHandleKey(event, item, handle);
  }

  dispatchHandleKey(event, item, handle) {
    const arrowOffset = ARROW_OFFSETS[event.key];
    if (event.altKey && arrowOffset) {
      event.preventDefault();
      this.stepItem(item, arrowOffset, "handle", true);
    } else if (event.key === " " || event.key === "Enter") {
      event.preventDefault();
      this.toggleGrab(item, handle);
    } else if (this.#grabbed === item) {
      this.handleGrabbedKey(event, item, handle, arrowOffset);
    }
  }

  handleGrabbedKey(event, item, handle, arrowOffset) {
    if (arrowOffset) {
      event.preventDefault();
      return this.stepItem(item, arrowOffset, "handle", false);
    }
    if (event.key !== "Escape") return;
    event.preventDefault();
    const list = this.querySelector("#lineups-list");
    if (list) this.#grabOrigin.forEach((entry) => list.append(entry));
    handle.removeAttribute("aria-pressed");
    handle.focus();
    this.#grabbed = null;
    this.#grabOrigin = [];
    this.announce("Reorder cancelled.");
  }

  toggleGrab(item, handle) {
    if (this.#grabbed === item) {
      const items = this.items();
      const changed = items.some((entry, idx) => entry !== this.#grabOrigin[idx]);
      handle.removeAttribute("aria-pressed");
      this.#grabbed = null;
      this.#grabOrigin = [];
      if (changed) this.saveOrder(item, items.indexOf(item), items.length, "handle");
      return;
    }
    this.#grabbed = item;
    this.#grabOrigin = this.items();
    handle.setAttribute("aria-pressed", "true");
    this.announce(
      `Picked up ${item.dataset.lineupName}. Use arrow keys to move, Enter or Space to drop.`,
    );
  }

  stepItem(item, offset, focusKind, commit) {
    const items = this.items();
    const to = items.indexOf(item) + offset;
    if (to < 0 || to >= items.length) return;
    items[to].insertAdjacentElement(offset < 0 ? "beforebegin" : "afterend", item);
    if (commit) return this.saveOrder(item, to, items.length, focusKind);
    item.querySelector("[data-lineup-drag-handle]")?.focus();
    this.announce(`${item.dataset.lineupName} at position ${to + 1} of ${items.length}.`);
  }

  async saveOrder(item, toIndex, total, focusKind) {
    if (this.#busy) return;
    this.#busy = true;
    this.#sortable?.option("disabled", true);
    this.setAttribute("aria-busy", "true");
    this.setReorderError("");
    this.announce("");
    this.#pendingFocus = { key: item.dataset.lineupKey, kind: focusKind };
    const references = this.items()
      .map((entry) => entry.dataset.lineupRef)
      .join(",");
    try {
      await dispatchHtmx(this, "reorder", { references });
      this.announce(`${item.dataset.lineupName} moved to position ${toIndex + 1} of ${total}.`);
    } catch (error) {
      await this.recoverOrder(error.message);
    } finally {
      this.#busy = false;
      this.removeAttribute("aria-busy");
      this.#sortable?.option("disabled", false);
      this.restoreFocus();
    }
  }

  async recoverOrder(message) {
    document.getElementById("request-error")?.setAttribute("hidden", "");
    this.setReorderError(message || GENERIC_LINEUP_ERROR);
    const recovery = document.getElementById("lineups-recovery");
    if (!recovery) return;
    try {
      await dispatchHtmx(recovery, "reconcile", null);
    } catch {
      this.setReorderError("Unable to reload order. Refresh before reordering again.");
    }
  }

  restoreFocus() {
    if (!this.#pendingFocus) return;
    const { key, kind } = this.#pendingFocus;
    this.#pendingFocus = null;
    const row = key ? this.querySelector(`li[data-lineup-key="${key}"]`) : null;
    const selector = FOCUS_SELECTORS[kind] ?? FOCUS_SELECTORS.handle;
    row?.querySelector(selector)?.focus({ preventScroll: true });
  }

  announce(message) {
    const el = document.getElementById("lineup-reorder-status");
    if (el) el.textContent = message;
  }

  setReorderError(message) {
    const el = document.getElementById("lineup-reorder-error");
    if (el) Object.assign(el, { textContent: message, hidden: !message });
  }
}

if (!customElements.get("lineup-reorder")) customElements.define("lineup-reorder", LineupReorder);
