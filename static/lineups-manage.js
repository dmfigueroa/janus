const ARROW_OFFSETS = { ArrowUp: -1, ArrowDown: 1 };

function dispatchReorder(source, values, signal) {
  source.setAttribute("hx-vals", JSON.stringify(values));
  return new Promise((resolve) => {
    source.addEventListener(
      "htmx:afterRequest",
      () => {
        source.removeAttribute("hx-vals");
        resolve();
      },
      { once: true, signal },
    );
    source.dispatchEvent(new CustomEvent("reorder", { bubbles: true }));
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
      if (oldIndex !== newIndex && newIndex != null) onDrop(item);
    },
  });
}

const LINEUP_REORDER_PHASE = { idle: "idle", grabbed: "grabbed", saving: "saving" };

class LineupReorder extends HTMLElement {
  #events = null;
  #phase = LINEUP_REORDER_PHASE.idle;
  #sortable = null;
  #grabbed = null;
  #grabOrigin = [];
  #pendingFocusKey = null;

  connectedCallback() {
    this.#events = new AbortController();
    const { signal } = this.#events;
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
    this.#sortable = createSortable(this.querySelector("#lineups-list"), (item) => {
      this.saveOrder(item);
    });
  }

  handleAfterSwap(event) {
    const target = event.detail?.target;
    if (!(target instanceof Element)) return;
    if (target !== this && target.id !== "lineups-list" && !this.contains(target)) return;
    this.initSortable();
    this.restoreFocus();
  }

  handleKeydown(event) {
    if (this.#phase === LINEUP_REORDER_PHASE.saving || !(event.target instanceof Element)) return;
    const handle = event.target.closest("[data-lineup-drag-handle]");
    const item = handle?.closest("li[data-lineup-ref]");
    if (handle && item) this.dispatchHandleKey(event, item, handle);
  }

  dispatchHandleKey(event, item, handle) {
    const arrowOffset = ARROW_OFFSETS[event.key];
    if (event.altKey && arrowOffset) {
      event.preventDefault();
      this.stepItem(item, arrowOffset, true);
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
      return this.stepItem(item, arrowOffset, false);
    }
    if (event.key !== "Escape") return;
    event.preventDefault();
    const list = this.querySelector("#lineups-list");
    if (list) this.#grabOrigin.forEach((entry) => list.append(entry));
    handle.removeAttribute("aria-pressed");
    handle.focus();
    this.#grabbed = null;
    this.#grabOrigin = [];
    this.#phase = LINEUP_REORDER_PHASE.idle;
    this.announce("Reorder cancelled.");
  }

  toggleGrab(item, handle) {
    if (this.#phase === LINEUP_REORDER_PHASE.grabbed && this.#grabbed === item) {
      const items = this.items();
      const changed = items.some((entry, idx) => entry !== this.#grabOrigin[idx]);
      handle.removeAttribute("aria-pressed");
      this.#grabbed = null;
      this.#grabOrigin = [];
      this.#phase = LINEUP_REORDER_PHASE.idle;
      if (changed) this.saveOrder(item);
      return;
    }
    this.#phase = LINEUP_REORDER_PHASE.grabbed;
    this.#grabbed = item;
    this.#grabOrigin = this.items();
    handle.setAttribute("aria-pressed", "true");
    this.announce(
      `Picked up ${item.dataset.lineupName}. Use arrow keys to move, Enter or Space to drop.`,
    );
  }

  stepItem(item, offset, commit) {
    const items = this.items();
    const to = items.indexOf(item) + offset;
    if (to < 0 || to >= items.length) return;
    items[to].insertAdjacentElement(offset < 0 ? "beforebegin" : "afterend", item);
    if (commit) return this.saveOrder(item);
    item.querySelector("[data-lineup-drag-handle]")?.focus();
    this.announce(`${item.dataset.lineupName} at position ${to + 1} of ${items.length}.`);
  }

  async saveOrder(item) {
    if (this.#phase === LINEUP_REORDER_PHASE.saving) return;
    this.#phase = LINEUP_REORDER_PHASE.saving;
    this.#sortable?.option("disabled", true);
    this.#pendingFocusKey = item.dataset.lineupKey;
    const references = this.items()
      .map((entry) => entry.dataset.lineupRef)
      .join(",");
    try {
      await dispatchReorder(
        this,
        { references, moved: item.dataset.lineupRef },
        this.#events?.signal,
      );
    } finally {
      this.#phase = LINEUP_REORDER_PHASE.idle;
      this.#sortable?.option("disabled", false);
      this.restoreFocus();
    }
  }

  restoreFocus() {
    if (!this.#pendingFocusKey) return;
    const key = this.#pendingFocusKey;
    this.#pendingFocusKey = null;
    const row = this.querySelector(`li[data-lineup-key="${key}"]`);
    row?.querySelector("[data-lineup-drag-handle]")?.focus({ preventScroll: true });
  }

  announce(message) {
    const el = document.getElementById("lineup-reorder-status");
    if (el) el.textContent = message;
  }
}

if (!customElements.get("lineup-reorder")) customElements.define("lineup-reorder", LineupReorder);
