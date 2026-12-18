const elementOf = (target) => (target instanceof Element ? target : null);

function syncMoveButtons(list) {
  const rows = [...list.querySelectorAll("[data-merge-row]")];
  rows.forEach((row, index) => {
    const up = row.querySelector("[data-merge-move='up']");
    const down = row.querySelector("[data-merge-move='down']");
    if (up) up.disabled = index === 0;
    if (down) down.disabled = index === rows.length - 1;
  });
}

function moveRow(button) {
  const row = button.closest("[data-merge-row]");
  const list = row?.parentElement;
  if (!row || !list) return;
  const up = button.dataset.mergeMove === "up";
  const sibling = up ? row.previousElementSibling : row.nextElementSibling;
  if (!sibling) return;
  list.insertBefore(up ? row : sibling, up ? sibling : row);
  syncMoveButtons(list);
}

const MERGE_PHASE = { browsing: "browsing", selecting: "selecting" };

class WatchlistMerge extends HTMLElement {
  #phase = MERGE_PHASE.browsing;
  selectedIds = [];

  connectedCallback() {
    this.events = new AbortController();
    const { signal } = this.events;
    this.addEventListener("click", this.onClick, { signal });
    this.addEventListener("change", this.onChange, { signal });
    document.addEventListener("htmx:afterSwap", this.onAfterSwap, { signal });
    document.addEventListener("htmx:afterSettle", this.onAfterSwap, { signal });
    document.body.addEventListener("merge-finished", this.onFinished, { signal });
  }

  disconnectedCallback() {
    this.events?.abort();
  }

  onClick = (event) => {
    const target = elementOf(event.target);
    if (!target) return;
    const move = target.closest("[data-merge-move]");
    if (move) return moveRow(move);
    if (target.closest("[data-merge-enter]")) return this.enter();
    if (target.closest("[data-merge-cancel]")) return this.exit();
    if (target.closest("[data-merge-open]")) this.open();
  };

  onChange = (event) => {
    const box = elementOf(event.target)?.closest(".merge-toggle-input");
    if (box instanceof HTMLInputElement) this.toggle(box);
  };

  onAfterSwap = (event) => {
    const target = event.detail?.target;
    if (target?.id === "watchlist-browse" || target?.closest?.("#watchlist-browse")) {
      this.restoreChecks();
    }
  };

  onFinished = () => {
    this.exit();
  };

  enter() {
    this.#phase = MERGE_PHASE.selecting;
    this.setAttribute("data-selecting", "");
    this.renderCount();
  }

  exit() {
    this.#phase = MERGE_PHASE.browsing;
    this.selectedIds = [];
    this.removeAttribute("data-selecting");
    for (const box of this.querySelectorAll(".merge-toggle-input")) box.checked = false;
    const title = this.querySelector("[data-merge-title]");
    if (title) title.textContent = "My Lists";
  }

  toggle(box) {
    if (this.#phase !== MERGE_PHASE.selecting) return;
    const id = box.value;
    if (box.checked && !this.selectedIds.includes(id)) this.selectedIds.push(id);
    if (!box.checked) this.selectedIds = this.selectedIds.filter((selected) => selected !== id);
    this.renderCount();
  }

  restoreChecks() {
    this.querySelectorAll(".merge-toggle-input").forEach((box) => {
      box.checked = this.selectedIds.includes(box.value);
    });
  }

  renderCount() {
    const title = this.querySelector("[data-merge-title]");
    const merge = this.querySelector("[data-merge-open]");
    if (title) title.textContent = `${this.selectedIds.length} selected`;
    if (merge) merge.disabled = this.selectedIds.length < 2;
  }

  open() {
    if (this.#phase !== MERGE_PHASE.selecting || this.selectedIds.length < 2) return;
    const loader = document.getElementById("watchlist-merge-loader");
    if (!loader) return;
    loader.replaceChildren();
    this.selectedIds.forEach((id) => {
      const input = document.createElement("input");
      input.type = "hidden";
      input.name = "ids";
      input.value = id;
      loader.append(input);
    });
    loader.requestSubmit();
  }
}

customElements.define("watchlist-merge", WatchlistMerge);
