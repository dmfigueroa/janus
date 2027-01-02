const MERGE_PHASE = { browsing: "browsing", selecting: "selecting" };

const MOVE_DIRECTION = {
  up: { siblingKey: "previousElementSibling", fallback: "down" },
  down: { siblingKey: "nextElementSibling", fallback: "up" },
};

function syncMoveButtons(list) {
  const rows = [...list.querySelectorAll("[data-merge-row]")];
  rows.forEach((entry, index) => {
    entry.querySelector("[data-merge-move='up']").disabled = index === 0;
    entry.querySelector("[data-merge-move='down']").disabled = index === rows.length - 1;
  });
}

function moveRow(button) {
  const row = button.closest("[data-merge-row]");
  const spec = MOVE_DIRECTION[button.dataset.mergeMove];
  if (!row || !spec) return;
  const sibling = row[spec.siblingKey];
  if (!sibling || !row.parentElement) return;
  const focused = document.activeElement === button;
  sibling.insertAdjacentElement(button.dataset.mergeMove === "up" ? "beforebegin" : "afterend", row);
  syncMoveButtons(row.parentElement);
  if (focused && button.disabled) row.querySelector(`[data-merge-move='${spec.fallback}']`)?.focus();
}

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

  onClick = ({ target }) => {
    if (!(target instanceof Element)) return;
    const move = target.closest("[data-merge-move]");
    if (move) moveRow(move);
    else if (target.closest("[data-merge-enter]")) this.enter();
    else if (target.closest("[data-merge-cancel]")) this.exit();
    else if (target.closest("[data-merge-open]")) this.open();
  };

  onChange = ({ target }) => {
    const box = target instanceof Element ? target.closest(".merge-toggle-input") : null;
    if (box instanceof HTMLInputElement && this.#phase === MERGE_PHASE.selecting) {
      const id = box.value;
      this.selectedIds = box.checked
        ? [...new Set([...this.selectedIds, id])]
        : this.selectedIds.filter((selected) => selected !== id);
      this.renderCount();
    }
  };

  onAfterSwap = ({ detail }) => {
    if (detail?.target?.id === "watchlist-browse" || detail?.target?.closest?.("#watchlist-browse")) {
      this.querySelectorAll(".merge-toggle-input").forEach((box) => {
        box.checked = this.selectedIds.includes(box.value);
      });
    }
  };

  onFinished = () => this.exit();

  enter() {
    this.#phase = MERGE_PHASE.selecting;
    this.setAttribute("data-selecting", "");
    this.renderCount();
  }

  exit() {
    this.#phase = MERGE_PHASE.browsing;
    this.selectedIds = [];
    this.removeAttribute("data-selecting");
    this.querySelectorAll(".merge-toggle-input").forEach((box) => (box.checked = false));
    const title = this.querySelector("[data-merge-title]");
    if (title) title.textContent = "My Lists";
  }

  renderCount() {
    const title = this.querySelector("[data-merge-title]");
    const merge = this.querySelector("[data-merge-open]");
    if (title) title.textContent = `${this.selectedIds.length} selected`;
    if (merge) merge.disabled = this.selectedIds.length < 2;
  }

  open() {
    const loader = document.getElementById("watchlist-merge-loader");
    if (this.#phase !== MERGE_PHASE.selecting || this.selectedIds.length < 2 || !loader) return;
    loader.replaceChildren(
      ...this.selectedIds.map((value) =>
        Object.assign(document.createElement("input"), { type: "hidden", name: "ids", value }),
      ),
    );
    loader.requestSubmit();
  }
}

customElements.define("watchlist-merge", WatchlistMerge);
