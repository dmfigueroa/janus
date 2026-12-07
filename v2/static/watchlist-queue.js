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

  #resolveFocus() {
    const visibleRows = [...this.querySelectorAll(".timeline article[data-item-id]")].filter(
      (row) => !row.closest(".watched-run:not([open])"),
    );
    const selectedRow = visibleRows.find((row) => row.dataset.itemId === this.#selection);
    const nextUnwatchedRow = visibleRows.find((row) => !row.classList.contains("is-watched"));
    const focusedRow = selectedRow ?? nextUnwatchedRow ?? visibleRows[0];

    return { focusedRow, isNextToWatch: focusedRow === nextUnwatchedRow };
  }

  #renderFocus() {
    const { focusedRow, isNextToWatch } = this.#resolveFocus();
    const previousPick = this.querySelector('.queue-pick[aria-pressed="true"]');
    previousPick?.setAttribute("aria-pressed", "false");

    this.#panel.hidden = !focusedRow;
    if (!focusedRow) return;

    focusedRow.querySelector(".queue-pick").setAttribute("aria-pressed", "true");
    this.#renderFocusCard(focusedRow, isNextToWatch);
  }

  #renderFocusCard(row, isNextToWatch) {
    const poster = row.querySelector(".poster-slot").cloneNode(true);
    poster.querySelector("img")?.removeAttribute("loading");
    const content = row.querySelector(".item-content").cloneNode(true);
    const isWatched = row.classList.contains("is-watched");

    this.querySelector("[data-queue-label]").textContent = isNextToWatch
      ? "Next to watch"
      : "Selected item";
    this.querySelector("[data-queue-preview]").replaceChildren(poster, content);
    this.#watch.textContent = isWatched ? "Mark unwatched" : "Mark watched";
  }
}

customElements.define("watchlist-queue", WatchlistQueue);
