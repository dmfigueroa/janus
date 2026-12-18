import { WatchlistReorderGroups } from "@janus/watchlist-reorder-groups";

const REORDER_PHASE = { idle: "idle", dragging: "dragging", saving: "saving" };

class WatchlistReorder extends HTMLElement {
  #events = null;
  #sortableReady = false;
  #openMenu = null;
  constructor() {
    super();
    this.phase = REORDER_PHASE.idle;
    this.state = this.attachInternals?.().states;
    this.onKeydown = (event) => this.handleKeydown(event);
    this.onPointerStart = (event) => this.handlePointerStart(event);
    this.onClick = (event) => this.handleClick(event);
    this.onMenuToggle = (event) => this.handleMenuToggle(event);
    this.onBeforeRequest = (event) => this.handleBeforeRequest(event);
    this.onBeforeSwap = (event) => this.handleBeforeSwap(event);
    this.onAfterSwap = (event) => this.handleAfterSwap(event);
  }
  connectedCallback() {
    this.#events = new AbortController();
    const { signal } = this.#events;
    this.addEventListener("keydown", this.onKeydown, { signal });
    this.addEventListener("pointerdown", this.onPointerStart, { capture: true, signal });
    this.addEventListener("touchstart", this.onPointerStart, {
      capture: true,
      passive: true,
      signal,
    });
    this.addEventListener("click", this.onClick, { capture: true, signal });
    this.addEventListener("toggle", this.onMenuToggle, { capture: true, signal });
    document.addEventListener("htmx:beforeRequest", this.onBeforeRequest, { signal });
    document.addEventListener("htmx:beforeSwap", this.onBeforeSwap, { signal });
    document.addEventListener("htmx:afterSwap", this.onAfterSwap, { signal });
  }
  disconnectedCallback() {
    this.#events?.abort();
    this.#openMenu = null;
    this.destroyGroups();
  }
  get recovery() {
    return document.getElementById("reorder-recovery");
  }
  handlePointerStart(event) {
    if (this.#sortableReady || this.blocked()) return;
    if (!(event.target instanceof Element) || !event.target.closest(".reorder-handle")) return;
    this.initializeGroups();
  }
  handleClick(event) {
    if (this.isBusy()) {
      event.preventDefault();
      event.stopImmediatePropagation();
      return;
    }
    if (
      this.phase === REORDER_PHASE.dragging &&
      event.target instanceof Element &&
      event.target.closest("[data-item-actions-trigger]")
    ) {
      event.preventDefault();
      event.stopImmediatePropagation();
    }
  }
  handleMenuToggle(event) {
    const menu = event.target;
    if (!(menu instanceof Element) || !menu.matches(".item-actions-menu")) return;
    if (event.newState === "open") this.#openMenu = menu;
    else if (this.#openMenu === menu) this.#openMenu = null;
  }
  isBusy() {
    return this.phase === REORDER_PHASE.saving || this.getAttribute("aria-busy") === "true";
  }
  handleBeforeRequest(event) {
    const source = event.detail?.elt ?? event.detail?.requestConfig?.elt;
    if (source === this || source === this.recovery) {
      this.pendingXhr = event.detail?.xhr;
      return;
    }
    if (this.blocked() && source instanceof Node && this.contains(source)) {
      event.preventDefault();
    }
  }
  handleBeforeSwap(event) {
    if (!this.swapAffectsTimeline(event)) return;
    if (this.isOwnRequest(event)) {
      this.destroyGroups();
      return;
    }
    if (this.blocked()) event.preventDefault();
    else this.destroyGroups();
  }
  handleAfterSwap(event) {
    if (this.swapAffectsTimeline(event)) this.#openMenu = null;
  }
  swapAffectsTimeline(event) {
    const target = event.detail?.target;
    return Boolean(target && (target === this || this.contains(target) || target.contains(this)));
  }
  blocked() {
    return this.phase !== REORDER_PHASE.idle || this.isBusy();
  }
  setDragging(dragging) {
    if (this.phase !== REORDER_PHASE.saving) {
      this.phase = dragging ? REORDER_PHASE.dragging : REORDER_PHASE.idle;
    }
    this.toggleAttribute("data-dragging", dragging);
    if (dragging) {
      this.#openMenu?.hidePopover?.();
      this.#openMenu = null;
    }
  }
  isOwnRequest(event) {
    const source =
      event.detail?.requestConfig?.elt ??
      (event.detail?.xhr && event.detail.xhr === this.pendingXhr ? this.pendingSource : null);
    return (
      Boolean(source) && [this, this.recovery].includes(source) && event.detail?.target === this
    );
  }
  announce(message) {
    const status = this.querySelector("#reorder-status");
    if (status) status.textContent = message;
  }
  async save(row, reference, position) {
    if (this.blocked() || !reference) return;
    this.phase = REORDER_PHASE.saving;
    this.state?.add("busy");
    if (this.#sortableReady) WatchlistReorderGroups.setDisabled(this, true);
    this.setAttribute("aria-busy", "true");
    this.announce("Saving order…");
    const expanded = WatchlistReorderGroups.expandedIds(this);
    const activeId = row.dataset.itemId;
    const scroll = window.scrollY;
    try {
      await this.request(this, "reorder", {
        movedItemId: activeId,
        referenceItemId: reference.dataset.itemId,
        position,
      });
    } catch {
      // A failed response may follow a committed write. Re-read without retrying it.
      this.announce("Unable to save order. Restoring current order…");
      try {
        await this.request(this.recovery, "reconcile", { expand: activeId });
        this.announce("Current order restored. Check the order before trying again.");
      } catch {
        this.announce("Unable to reload order. Refresh before reordering again.");
        return;
      }
    }
    this.restore(expanded, activeId, scroll);
  }
  request(source, trigger, values) {
    return WatchlistReorderGroups.dispatchRequest(
      this,
      source,
      trigger,
      values,
      this.#events?.signal,
    );
  }
  restore(expanded, activeId, scroll) {
    WatchlistReorderGroups.restoreExpanded(this, expanded, activeId, this.#events?.signal);
    this.querySelector(`[data-item-id="${activeId}"] button`)?.focus({ preventScroll: true });
    window.scrollTo({ top: scroll });
    this.phase = REORDER_PHASE.idle;
    this.state?.delete("busy");
    if (this.#sortableReady) WatchlistReorderGroups.setDisabled(this, false);
    this.removeAttribute("aria-busy");
  }
  initializeGroups() {
    WatchlistReorderGroups.initialize(this);
    this.#sortableReady = true;
  }
  destroyGroups() {
    if (!this.#sortableReady) return;
    WatchlistReorderGroups.destroy(this);
    this.#sortableReady = false;
  }
  saveDrop(row) {
    const anchor = WatchlistReorderGroups.dropAnchor(this, row);
    if (anchor) this.save(row, anchor.reference, anchor.position);
  }
  handleKeydown(event) {
    if (!event.altKey || !["ArrowUp", "ArrowDown"].includes(event.key)) return;
    const row = event.target.closest("article");
    if (!row || this.blocked()) return;
    event.preventDefault();
    const anchor = WatchlistReorderGroups.keyboardAnchor(this, row, event.key);
    if (!anchor) return;
    anchor.reference.insertAdjacentElement(
      anchor.position === "before" ? "beforebegin" : "afterend",
      row,
    );
    this.save(row, anchor.reference, anchor.position);
  }
}
if (!customElements.get("watchlist-reorder"))
  customElements.define("watchlist-reorder", WatchlistReorder);
