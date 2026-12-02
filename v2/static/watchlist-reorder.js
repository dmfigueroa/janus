import {
  destroyReorderGroups,
  expandedWatchedIds,
  initializeReorderGroups,
  reorderEventSource,
  restoreExpandedWatchedGroups,
  sendReorderRequest,
  setReorderGroupsDisabled,
  visibleReorderRows,
} from "@janus/watchlist-reorder-groups";

class WatchlistReorder extends HTMLElement {
  phase = "idle";
  pendingSource = null;
  pendingXhr = null;
  lifecycleController = null;
  requestController = null;
  state = this.attachInternals?.().states;

  connectedCallback() {
    this.lifecycleController?.abort();
    this.lifecycleController = new AbortController();
    const { signal } = this.lifecycleController;
    this.addEventListener("keydown", this.handleKeydown, { signal });
    this.addEventListener("htmx:responseError", this.handleLocalError, { signal });
    this.addEventListener("htmx:sendError", this.handleLocalError, { signal });
    document.addEventListener("htmx:beforeRequest", this.handleBeforeRequest, { signal });
    document.addEventListener("htmx:beforeSwap", this.handleBeforeSwap, { signal });
    document.addEventListener("htmx:afterSwap", this.handleAfterSwap, { signal });
    this.initializeGroups();
  }

  clearBusy() {
    this.state?.delete("busy");
    this.removeAttribute("aria-busy");
  }

  disconnectedCallback() {
    this.lifecycleController?.abort();
    this.lifecycleController = null;
    this.requestController?.abort();
    this.requestController = null;
    this.removeAttribute("hx-vals");
    this.pendingSource = null;
    this.pendingXhr = null;
    this.phase = "idle";
    this.clearBusy();
    destroyReorderGroups(this);
  }

  get recovery() {
    return document.getElementById("reorder-recovery");
  }

  canReorder() {
    return this.phase === "idle" && this.getAttribute("aria-busy") !== "true";
  }

  blocksExternalSwap() {
    return this.phase === "dragging" || this.phase === "saving" || this.phase === "reconciling";
  }

  handleLocalError = (event) => {
    if (reorderEventSource(event) === this) event.preventDefault();
  };

  handleBeforeRequest = (event) => {
    const source = event.detail?.elt ?? event.detail?.requestConfig?.elt;
    if (source === this.pendingSource) this.pendingXhr = event.detail?.xhr ?? null;
  };

  handleBeforeSwap = (event) => {
    if (!this.swapAffectsTimeline(event)) return;
    if (this.isOwnRequest(event)) destroyReorderGroups(this);
    else if (this.blocksExternalSwap()) event.preventDefault();
  };

  handleAfterSwap = (event) => {
    if (!this.swapAffectsTimeline(event)) return;
    if (this.phase === "locked") this.phase = "idle";
    this.initializeGroups();
  };

  swapAffectsTimeline(event) {
    const target = event.detail?.target;
    return Boolean(target && (target === this || this.contains(target) || target.contains(this)));
  }

  setDragging(dragging) {
    if (dragging && !this.canReorder()) return;
    if (dragging || this.phase === "dragging") this.phase = dragging ? "dragging" : "idle";
    const disabled = !this.canReorder();
    for (const trigger of this.querySelectorAll("[data-item-actions-trigger]"))
      trigger.disabled = disabled;
    if (dragging)
      for (const menu of this.querySelectorAll(".item-actions-menu")) menu.hidePopover?.();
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

  visible() {
    return visibleReorderRows(this);
  }

  async save(row, reference, position) {
    if (!this.canReorder() || !reference) return;
    this.phase = "saving";
    this.state?.add("busy");
    setReorderGroupsDisabled(this, true);
    this.setAttribute("aria-busy", "true");
    for (const button of this.querySelectorAll("button")) button.disabled = true;
    this.announce("Saving order…");
    const expanded = expandedWatchedIds(this);
    const activeId = row.dataset.itemId;
    const scroll = window.scrollY;
    try {
      await this.request(this, "reorder", {
        movedItemId: activeId,
        referenceItemId: reference.dataset.itemId,
        position,
      });
    } catch {
      if (!this.isConnected) return;
      this.phase = "reconciling";
      // A failed response may follow a committed write. Re-read without retrying it.
      this.announce("Unable to save order. Restoring current order…");
      try {
        await this.request(this.recovery, "reconcile");
        if (!this.isConnected) return;
        this.announce("Current order restored. Check the order before trying again.");
      } catch {
        if (!this.isConnected) return;
        this.phase = "locked";
        this.clearBusy();
        this.announce("Unable to reload order. Refresh before reordering again.");
        return;
      }
    }
    if (this.isConnected) this.restore(expanded, activeId, scroll);
  }

  request(source, trigger, values) {
    if (!source) return Promise.reject(new Error("Missing request target."));
    this.requestController?.abort();
    const controller = new AbortController();
    this.requestController = controller;
    this.pendingSource = source;
    this.pendingXhr = null;
    return sendReorderRequest({
      source,
      trigger,
      values,
      controller,
      getPendingXhr: () => this.pendingXhr,
      onDone: () => {
        if (this.pendingSource === source) this.pendingSource = null;
        this.pendingXhr = null;
        if (this.requestController === controller) this.requestController = null;
      },
    });
  }

  restore(expanded, activeId, scroll) {
    restoreExpandedWatchedGroups(this, expanded, activeId);
    this.phase = "idle";
    this.initializeGroups();
    this.querySelector(`[data-item-id="${activeId}"] button`)?.focus({ preventScroll: true });
    window.scrollTo({ top: scroll });
    this.clearBusy();
    setReorderGroupsDisabled(this, false);
  }

  initializeGroups() {
    initializeReorderGroups(this, {
      animation: window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ? 0 : 150,
      canMove: () => this.canReorder(),
      onStart: () => this.setDragging(true),
      onEnd: (event) => {
        this.setDragging(false);
        const unchanged = event.from === event.to && event.oldIndex === event.newIndex;
        if (!this.canReorder() || unchanged) return;
        this.saveDrop(event.item);
      },
    });
  }

  saveDrop(row) {
    const order = this.visible();
    const index = order.indexOf(row);
    const reference = order[index - 1] ?? order[index + 1];
    this.save(row, reference, index > 0 ? "after" : "before");
  }

  handleKeydown = (event) => {
    if (!event.altKey || (event.key !== "ArrowUp" && event.key !== "ArrowDown")) return;
    const row = event.target.closest("article");
    if (!row || !this.canReorder()) return;
    event.preventDefault();
    const order = this.visible();
    const up = event.key === "ArrowUp";
    const reference = order[order.indexOf(row) + (up ? -1 : 1)];
    if (!reference) return;
    reference.insertAdjacentElement(up ? "beforebegin" : "afterend", row);
    this.save(row, reference, up ? "before" : "after");
  };
}

if (!customElements.get("watchlist-reorder")) {
  customElements.define("watchlist-reorder", WatchlistReorder);
}
