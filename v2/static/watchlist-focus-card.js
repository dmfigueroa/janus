class WatchlistFocusCard extends HTMLElement {
  #events;

  connectedCallback() {
    this.#events = new AbortController();
    const queue = this.closest(".watchlist-queue");
    const toolbar = this.closest(".watchlist")?.querySelector(".watchlist-toolbar");
    if (!queue || !toolbar) return;

    const { signal } = this.#events;
    const mobile = window.matchMedia("(width < 48rem)");

    const syncToolbarHeight = () => {
      const toolbarHeight = toolbar.getBoundingClientRect().height;
      queue.style.setProperty("--focus-toolbar-height", `${toolbarHeight}px`);
    };

    const syncCollapse = () => {
      if (!mobile.matches) {
        this.removeAttribute("data-collapsed");
        queue.style.removeProperty("--focus-collapse-delta");
        return;
      }
      const toolbarBottom = toolbar.getBoundingClientRect().bottom;
      const shouldCollapse = queue.getBoundingClientRect().top < toolbarBottom;
      this.#applyCollapse(queue, shouldCollapse);
    };

    const handleResize = () => {
      this.removeAttribute("data-collapsed");
      queue.style.removeProperty("--focus-collapse-delta");
      syncToolbarHeight();
      syncCollapse();
    };

    syncToolbarHeight();
    syncCollapse();
    window.addEventListener("scroll", syncCollapse, { passive: true, signal });
    window.addEventListener("resize", handleResize, { signal });
  }

  #applyCollapse(queue, shouldCollapse) {
    if (!shouldCollapse) {
      this.removeAttribute("data-collapsed");
      queue.style.removeProperty("--focus-collapse-delta");
      return;
    }
    if (this.hasAttribute("data-collapsed")) return;

    const expandedHeight = this.getBoundingClientRect().height;
    this.setAttribute("data-collapsed", "");
    if (!queue.style.getPropertyValue("--focus-collapse-delta")) {
      const collapsedHeight = this.getBoundingClientRect().height;
      const delta = Math.max(0, expandedHeight - collapsedHeight);
      queue.style.setProperty("--focus-collapse-delta", `${delta}px`);
    }
  }

  disconnectedCallback() {
    this.#events?.abort();
  }
}

customElements.define("watchlist-focus-card", WatchlistFocusCard);
