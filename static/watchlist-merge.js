const MERGE_PHASE = { browsing: "browsing", selecting: "selecting" };
const elementOf = (target) => (target instanceof Element ? target : null);

function moveRow(button) {
  const row = button.closest("[data-merge-row]");
  const list = row?.parentElement;
  if (!row || !list) return;
  const up = button.dataset.mergeMove === "up";
  const sibling = up ? row.previousElementSibling : row.nextElementSibling;
  if (!sibling) return;
  list.insertBefore(up ? row : sibling, up ? sibling : row);
  const rows = [...list.querySelectorAll("[data-merge-row]")];
  rows.forEach((entry, index) => {
    const upBtn = entry.querySelector("[data-merge-move='up']");
    const downBtn = entry.querySelector("[data-merge-move='down']");
    if (upBtn) upBtn.disabled = index === 0;
    if (downBtn) downBtn.disabled = index === rows.length - 1;
  });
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
    const el = elementOf(target);
    if (!el) return;
    const move = el.closest("[data-merge-move]");
    if (move) return moveRow(move);
    if (el.closest("[data-merge-enter]")) return this.enter();
    if (el.closest("[data-merge-cancel]")) return this.exit();
    if (el.closest("[data-merge-open]")) this.open();
  };
  onChange = ({ target }) => {
    const box = elementOf(target)?.closest(".merge-toggle-input");
    if (box instanceof HTMLInputElement) this.toggle(box);
  };
  onAfterSwap = ({ detail }) => {
    const target = detail?.target;
    if (target?.id === "watchlist-browse" || target?.closest?.("#watchlist-browse")) {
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
    loader.replaceChildren(
      ...this.selectedIds.map((id) =>
        Object.assign(document.createElement("input"), { type: "hidden", name: "ids", value: id }),
      ),
    );
    loader.requestSubmit();
  }
}

customElements.define("watchlist-merge", WatchlistMerge);
