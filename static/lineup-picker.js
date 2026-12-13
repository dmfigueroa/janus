class LineupPicker extends HTMLElement {
  #events;

  connectedCallback() {
    this.#events = new AbortController();
    const field = this.querySelector("input");
    const stacks = [...this.querySelectorAll("[data-watch-now-pick]")];
    const empty = this.querySelector('[role="status"]');

    const filter = () => {
      const query = field.value.trim().toLocaleLowerCase();
      for (const stack of stacks) {
        const name = stack.querySelector(".watch-now-picker-name").textContent;
        stack.hidden = !name.toLocaleLowerCase().includes(query);
      }
      empty.hidden = stacks.some((stack) => !stack.hidden);
    };

    field.addEventListener("input", filter, { signal: this.#events.signal });
    filter();
  }

  disconnectedCallback() {
    this.#events.abort();
  }
}

customElements.define("lineup-picker", LineupPicker);
