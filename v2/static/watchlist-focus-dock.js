class WatchlistFocusDock extends HTMLElement {
  #events;

  connectedCallback() {
    const toolbar = this.closest(".watchlist").querySelector(".watchlist-toolbar");
    const fullCardAction = this.parentElement.querySelector(":scope > .queue-watch");
    this.#events = new AbortController();
    const { signal } = this.#events;

    const updateVisibility = () => {
      const actionTop = fullCardAction.getBoundingClientRect().top;
      const toolbarBottom = toolbar.getBoundingClientRect().bottom;
      this.style.setProperty("--queue-dock-top", `${toolbarBottom}px`);
      this.hidden = actionTop >= toolbarBottom;
    };

    window.addEventListener("scroll", updateVisibility, { passive: true, signal });
    window.addEventListener("resize", updateVisibility, { signal });
    updateVisibility();
  }

  disconnectedCallback() {
    this.#events.abort();
  }
}

customElements.define("watchlist-focus-dock", WatchlistFocusDock);
