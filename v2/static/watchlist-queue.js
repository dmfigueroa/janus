class WatchlistQueue extends HTMLElement {
  #events;
  #selection;
  #panel;
  #watch;

  connectedCallback() {
    this.#panel = this.querySelector(".queue-focus");
    this.#watch = this.querySelector("[data-queue-watch]");
    this.#events = new AbortController();
    const { signal } = this.#events;
    this.addEventListener("click", this.#pick, { signal });
    this.addEventListener("toggle", this.#onToggle, { capture: true, signal });
    this.addEventListener("htmx:afterSwap", this.#onSwap, { signal });
    this.#watch.addEventListener("click", this.#markWatched, { signal });
    this.#renderFocus();
  }

  disconnectedCallback() {
    this.#events.abort();
  }

  #pick = (event) => {
    const pick = event.target.closest(".queue-pick");
    if (!pick) return;
    this.#selection = pick.closest("article").dataset.itemId;
    this.#renderFocus();
    if (event.detail > 0) this.#panel.scrollIntoView({ block: "nearest" });
  };

  #onToggle = (event) => {
    if (event.target.matches(".watched-run")) this.#renderFocus();
  };

  #onSwap = (event) => {
    if (event.detail.target.matches(".timeline")) this.#renderFocus();
  };

  #markWatched = () => {
    this.querySelector('.queue-pick[aria-pressed="true"]')
      ?.closest("article")
      .querySelector(".item-status")
      .click();
  };

  #focusedRow(rows, next) {
    return rows.find((row) => row.dataset.itemId === this.#selection) ?? next ?? rows[0];
  }

  #renderFocus() {
    const rows = [...this.querySelectorAll(".timeline article[data-item-id]")].filter(
      (row) => !row.closest(".watched-run:not([open])"),
    );
    const next = rows.find((row) => !row.classList.contains("is-watched"));
    const focused = this.#focusedRow(rows, next);
    const previous = this.querySelector('.queue-pick[aria-pressed="true"]');
    previous?.setAttribute("aria-pressed", "false");
    this.#panel.hidden = !focused;
    if (!focused) return;

    focused.querySelector(".queue-pick").setAttribute("aria-pressed", "true");
    this.querySelector("[data-queue-label]").textContent =
      focused === next ? "Next to watch" : "Selected item";
    const poster = focused.querySelector(".poster-slot").cloneNode(true);
    poster.querySelector("img")?.removeAttribute("loading");
    const content = focused.querySelector(".item-content").cloneNode(true);
    this.querySelector("[data-queue-preview]").replaceChildren(poster, content);
    this.#watch.textContent = focused.classList.contains("is-watched")
      ? "Mark unwatched"
      : "Mark watched";
  }
}

customElements.define("watchlist-queue", WatchlistQueue);
