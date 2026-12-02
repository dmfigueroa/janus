class LineupWatchlistFilter extends HTMLElement {
  #events = null;

  connectedCallback() {
    this.#events = new AbortController();
    const { signal } = this.#events;
    this.addEventListener("input", () => this.sync(), { signal });
    this.addEventListener("change", () => this.sync(), { signal });
    this.addEventListener("click", (event) => this.handleClick(event), { signal });
    this.addEventListener("keydown", (event) => this.handleKeydown(event), { signal });
  }

  disconnectedCallback() {
    this.#events?.abort();
    this.#events = null;
  }

  handleClick(event) {
    if (
      !(event.target instanceof Element) ||
      !event.target.closest("[data-lineup-clear-filters]")
    ) {
      return;
    }
    const search = this.querySelector("[data-lineup-search]");
    const selectedOnly = this.querySelector("[data-lineup-selected-only]");
    if (search instanceof HTMLInputElement) search.value = "";
    if (selectedOnly instanceof HTMLInputElement) selectedOnly.checked = false;
    this.sync();
  }

  handleKeydown(event) {
    if (
      event.key === "Enter" &&
      event.target instanceof Element &&
      event.target.matches("[data-lineup-search]")
    ) {
      event.preventDefault();
    }
  }

  sync() {
    const query = (this.querySelector("[data-lineup-search]")?.value ?? "").toLowerCase();
    const selectedOnly = Boolean(this.querySelector("[data-lineup-selected-only]")?.checked);
    const choices = [...this.querySelectorAll("[data-lineup-choice]")];

    const states = choices.map((choice) => {
      const checked = Boolean(choice.querySelector("[data-lineup-choice-input]")?.checked);
      const name = (choice.dataset.choiceName ?? "").toLowerCase();
      const visible = (!query || name.includes(query)) && (!selectedOnly || checked);
      choice.hidden = !visible;
      return { checked, visible };
    });

    const selectedCount = states.filter(({ checked }) => checked).length;
    const visibleCount = states.filter(({ visible }) => visible).length;

    const counter = this.querySelector("[data-lineup-selected-count]");
    if (counter) counter.textContent = `${selectedCount} selected`;

    const noMatches = this.querySelector("[data-lineup-no-matches]");
    if (noMatches) noMatches.hidden = choices.length === 0 || visibleCount > 0;
  }
}

if (!customElements.get("lineup-watchlist-filter")) {
  customElements.define("lineup-watchlist-filter", LineupWatchlistFilter);
}
