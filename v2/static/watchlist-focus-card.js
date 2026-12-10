class WatchlistFocusCard extends HTMLElement {
  #events = null;
  #observer = null;

  connectedCallback() {
    this.#events = new AbortController();
    const queue = this.closest(".watchlist-queue");
    const toolbar = this.closest(".watchlist")?.querySelector(".watchlist-toolbar");
    const sentinel = this.previousElementSibling;
    if (!queue || !toolbar || !(sentinel instanceof HTMLElement)) return;
    const mobile = window.matchMedia("(width < 48rem)");
    const rebuild = () => this.#setup(queue, toolbar, sentinel, mobile.matches);
    rebuild();
    window.addEventListener("resize", rebuild, { signal: this.#events.signal });
  }

  #setup(queue, toolbar, sentinel, isMobile) {
    this.#observer?.disconnect();
    this.#observer = null;
    this.removeAttribute("data-collapsed");
    this.style.removeProperty("--focus-slot-size");
    if (!isMobile || typeof IntersectionObserver !== "function") {
      queue.style.removeProperty("--focus-toolbar-height");
      return;
    }
    const toolbarHeight = toolbar.getBoundingClientRect().height;
    queue.style.setProperty("--focus-toolbar-height", `${toolbarHeight}px`);
    this.style.setProperty("--focus-slot-size", `${this.getBoundingClientRect().height}px`);
    this.#observer = new IntersectionObserver(
      ([entry]) => {
        const stuck =
          Boolean(entry) && !entry.isIntersecting && entry.boundingClientRect.top <= toolbarHeight;
        this.toggleAttribute("data-collapsed", stuck);
      },
      { rootMargin: `-${Math.ceil(toolbarHeight)}px 0px 0px 0px`, threshold: 0 },
    );
    this.#observer.observe(sentinel);
  }

  disconnectedCallback() {
    this.#observer?.disconnect();
    this.#observer = null;
    this.#events?.abort();
  }
}

if (!customElements.get("watchlist-focus-card")) {
  customElements.define("watchlist-focus-card", WatchlistFocusCard);
}
