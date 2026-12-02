import {
  GENERIC_LINEUP_ERROR,
  createLineupSortable,
  dispatchLineupHtmx,
  restoreManageRowFocus,
} from "@janus/lineups-helpers";

class LineupReorder extends HTMLElement {
  constructor() {
    super();
    this.busy = false;
    this.sortable = null;
    this.grabbed = null;
    this.grabOrigin = [];
    this.pendingFocus = null;
    this.onClick = (event) => this.handleClick(event);
    this.onChange = (event) => this.handleChange(event);
    this.onKeydown = (event) => this.handleKeydown(event);
    this.onAfterSwap = (event) => this.handleAfterSwap(event);
    this.onEnableDone = (event) => this.handleEnableDone(event);
  }
  connectedCallback() {
    this.addEventListener("click", this.onClick);
    this.addEventListener("change", this.onChange);
    this.addEventListener("keydown", this.onKeydown);
    document.addEventListener("htmx:afterSwap", this.onAfterSwap);
    document.addEventListener("htmx:afterRequest", this.onEnableDone);
    this.initSortable();
  }
  disconnectedCallback() {
    this.removeEventListener("click", this.onClick);
    this.removeEventListener("change", this.onChange);
    this.removeEventListener("keydown", this.onKeydown);
    document.removeEventListener("htmx:afterSwap", this.onAfterSwap);
    document.removeEventListener("htmx:afterRequest", this.onEnableDone);
    this.sortable?.destroy();
    this.sortable = null;
  }
  items() {
    return [...this.querySelectorAll("li[data-lineup-ref]")];
  }
  initSortable() {
    this.sortable?.destroy();
    this.sortable = createLineupSortable(this.querySelector("#lineups-list"), (item, index) => {
      this.saveOrder(item, index, this.items().length, "handle");
    });
  }
  handleAfterSwap(event) {
    const target = event.detail?.target;
    if (target && (target === this || target.id === "lineups-list" || this.contains(target))) {
      this.initSortable();
      restoreManageRowFocus(this, this.pendingFocus);
      this.pendingFocus = null;
    }
  }
  handleClick(event) {
    const button =
      event.target instanceof Element ? event.target.closest("[data-lineup-move]") : null;
    const item = button?.closest("li[data-lineup-ref]");
    if (!button || !item || this.busy) return;
    const offset = Number(button.dataset.lineupMove);
    if (Number.isFinite(offset)) this.stepItem(item, offset, offset < 0 ? "up" : "down", true);
  }
  handleChange(event) {
    const input = event.target;
    if (!(input instanceof HTMLInputElement) || !input.matches("[data-lineup-enable]")) return;
    const ref = input.dataset.lineupRef;
    if (!ref) return;
    const rowError = input.closest(".lineup-manage-row")?.querySelector("[data-lineup-row-error]");
    if (rowError) {
      rowError.textContent = "";
      rowError.hidden = true;
    }
    this.pendingFocus = {
      key: input.closest("li[data-lineup-key]")?.dataset.lineupKey,
      kind: "show",
    };
    input.disabled = true;
    input.dataset.prevChecked = input.checked ? "false" : "true";
    input.setAttribute(
      "hx-vals",
      JSON.stringify({ reference: ref, enabled: String(input.checked) }),
    );
    input.dispatchEvent(new CustomEvent("enable-change", { bubbles: true }));
  }
  handleEnableDone(event) {
    const source = event.detail?.elt;
    if (!(source instanceof HTMLInputElement) || !source.matches("[data-lineup-enable]")) return;
    source.removeAttribute("hx-vals");
    source.disabled = false;
    if (event.detail?.successful) return;
    document.getElementById("request-error")?.setAttribute("hidden", "");
    source.checked = source.dataset.prevChecked === "true";
    const rowError = source.closest(".lineup-manage-row")?.querySelector("[data-lineup-row-error]");
    if (rowError) {
      rowError.textContent =
        event.detail?.xhr?.getResponseHeader("x-janus-message") || GENERIC_LINEUP_ERROR;
      rowError.hidden = false;
    }
    this.pendingFocus = null;
  }
  handleKeydown(event) {
    const handle =
      event.target instanceof Element ? event.target.closest("[data-lineup-drag-handle]") : null;
    const item = handle?.closest("li[data-lineup-ref]");
    if (!handle || !item || this.busy) return;
    if (event.altKey && (event.key === "ArrowUp" || event.key === "ArrowDown")) {
      event.preventDefault();
      this.stepItem(item, event.key === "ArrowUp" ? -1 : 1, "handle", true);
    } else if (event.key === " " || event.key === "Enter") {
      event.preventDefault();
      this.toggleGrab(item, handle);
    } else if (this.grabbed === item && (event.key === "ArrowUp" || event.key === "ArrowDown")) {
      event.preventDefault();
      this.stepItem(item, event.key === "ArrowUp" ? -1 : 1, "handle", false);
    } else if (this.grabbed === item && event.key === "Escape") {
      event.preventDefault();
      const list = this.querySelector("#lineups-list");
      if (list) this.grabOrigin.forEach((entry) => list.append(entry));
      handle.removeAttribute("aria-pressed");
      handle.focus();
      this.grabbed = null;
      this.grabOrigin = [];
      this.announce("Reorder cancelled.");
    }
  }
  toggleGrab(item, handle) {
    if (this.grabbed === item) {
      const items = this.items();
      const changed = items.some((entry, idx) => entry !== this.grabOrigin[idx]);
      handle.removeAttribute("aria-pressed");
      this.grabbed = null;
      this.grabOrigin = [];
      if (changed) this.saveOrder(item, items.indexOf(item), items.length, "handle");
      return;
    }
    this.grabbed = item;
    this.grabOrigin = this.items();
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
    if (commit) this.saveOrder(item, to, items.length, focusKind);
    else {
      item.querySelector("[data-lineup-drag-handle]")?.focus();
      this.announce(`${item.dataset.lineupName} at position ${to + 1} of ${items.length}.`);
    }
  }
  async saveOrder(item, toIndex, total, focusKind) {
    if (this.busy) return;
    this.busy = true;
    this.sortable?.option("disabled", true);
    this.setAttribute("aria-busy", "true");
    this.setReorderError("");
    this.announce("");
    this.pendingFocus = { key: item.dataset.lineupKey, kind: focusKind };
    const references = this.items()
      .map((entry) => entry.dataset.lineupRef)
      .join(",");
    try {
      await dispatchLineupHtmx(this, "reorder", { references });
      this.announce(`${item.dataset.lineupName} moved to position ${toIndex + 1} of ${total}.`);
    } catch (error) {
      document.getElementById("request-error")?.setAttribute("hidden", "");
      this.setReorderError(error.message || GENERIC_LINEUP_ERROR);
      const recovery = document.getElementById("lineups-recovery");
      if (recovery) {
        try {
          await dispatchLineupHtmx(recovery, "reconcile", null);
        } catch {
          this.setReorderError("Unable to reload order. Refresh before reordering again.");
        }
      }
    } finally {
      this.busy = false;
      this.removeAttribute("aria-busy");
      this.sortable?.option("disabled", false);
      restoreManageRowFocus(this, this.pendingFocus);
      this.pendingFocus = null;
    }
  }
  announce(message) {
    const status = document.getElementById("lineup-reorder-status");
    if (status) status.textContent = message;
  }
  setReorderError(message) {
    const error = document.getElementById("lineup-reorder-error");
    if (!error) return;
    error.textContent = message;
    error.hidden = !message;
  }
}

if (!customElements.get("lineup-reorder")) {
  customElements.define("lineup-reorder", LineupReorder);
}
