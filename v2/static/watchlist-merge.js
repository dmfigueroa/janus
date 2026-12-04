const NAME_MESSAGE = "Please enter a name for the new watchlist";
const TARGET_MESSAGE = "Please select a target watchlist";

const elementOf = (target) => (target instanceof Element ? target : null);

const mergeFormFrom = (event) =>
  elementOf(event.detail?.requestConfig?.elt)?.closest("#watchlist-merge-form") || null;

function setError(form, message) {
  const error = form.querySelector("[data-merge-error]");
  if (!error) return;
  error.textContent = message;
  error.hidden = message.length === 0;
}

function draftError(form) {
  const mode = form.querySelector("input[name='targetMode']:checked")?.value;
  if (mode === "existing") {
    return form.querySelector("#merge-target-watchlist")?.value ? "" : TARGET_MESSAGE;
  }
  return form.querySelector("#new-watchlist-name")?.value.trim() ? "" : NAME_MESSAGE;
}

function existingNote(form) {
  const chosen = form.querySelector("#merge-target-watchlist")?.selectedOptions?.[0];
  const name = chosen?.value ? chosen.textContent : "the selected target";
  return `Items will be combined into “${name}”. Other selected watchlists will be removed.`;
}

function newNote(form) {
  const typed = form.querySelector("#new-watchlist-name")?.value.trim() || "a new watchlist";
  return `Items will be combined into “${typed}”. All selected source watchlists will be removed.`;
}

function refreshNote(form) {
  const note = form.querySelector("[data-merge-note]");
  if (!note) return;
  const existing = form.querySelector("input[name='targetMode']:checked")?.value === "existing";
  note.textContent = existing ? existingNote(form) : newNote(form);
}

function clickAction(host, target) {
  if (!target) return;
  const move = target.closest("[data-merge-move]");
  if (move) return moveRow(move);
  if (target.closest("[data-merge-enter]")) return host.enter();
  if (target.closest("[data-merge-cancel]")) return host.exit();
  if (target.closest("[data-merge-open]")) host.open();
}

function setPending(form, pending) {
  const footer = form.querySelector("[data-merge-footer]");
  if (pending) footer?.setAttribute("aria-busy", "true");
  if (!pending) footer?.removeAttribute("aria-busy");
  for (const button of form.querySelectorAll("[data-merge-footer] button, .dialog-close")) {
    button.disabled = pending;
  }
  const dialog = document.getElementById("watchlist-merge-dialog");
  dialog?.setAttribute("closedby", pending ? "none" : "any");
}

function openLoadedForm(target) {
  if (target?.id !== "watchlist-merge-form") return;
  const form = document.getElementById("watchlist-merge-form");
  if (!form?.hasAttribute("data-merge-loaded")) return;
  const dialog = document.getElementById("watchlist-merge-dialog");
  if (dialog && !dialog.open) dialog.showModal();
  refreshNote(form);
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

function syncMoveButtons(list) {
  const rows = [...list.querySelectorAll("[data-merge-row]")];
  rows.forEach((row, index) => {
    const up = row.querySelector("[data-merge-move='up']");
    const down = row.querySelector("[data-merge-move='down']");
    if (up) up.disabled = index === 0;
    if (down) down.disabled = index === rows.length - 1;
  });
}

class WatchlistMerge extends HTMLElement {
  selectedIds = [];

  connectedCallback() {
    this.events = new AbortController();
    const { signal } = this.events;
    this.addEventListener("click", this.onClick, { signal });
    this.addEventListener("change", this.onChange, { signal });
    this.addEventListener("input", this.onInput, { signal });
    this.addEventListener("submit", this.onSubmit, { capture: true, signal });
    document.addEventListener("htmx:beforeRequest", this.onBeforeRequest, { signal });
    document.addEventListener("htmx:afterRequest", this.onAfterRequest, { signal });
    document.addEventListener("htmx:afterSwap", this.onAfterSwap, { signal });
    document.addEventListener("htmx:afterSettle", this.onAfterSwap, { signal });
    document.body.addEventListener("merge-finished", this.onFinished, { signal });
  }

  disconnectedCallback() {
    this.events?.abort();
  }

  onClick = (event) => {
    clickAction(this, elementOf(event.target));
  };

  onChange = (event) => {
    const target = elementOf(event.target);
    const box = target?.closest(".merge-toggle-input");
    if (box) {
      this.toggle(box);
      return;
    }
    const form = target?.closest("#watchlist-merge-form");
    if (form) refreshNote(form);
  };

  onInput = (event) => {
    const form = elementOf(event.target)?.closest("#watchlist-merge-form");
    if (form) refreshNote(form);
  };

  onSubmit = (event) => {
    const form = event.target;
    if (!(form instanceof HTMLFormElement) || form.id !== "watchlist-merge-form") return;
    if (form.method.toLowerCase() === "get") return;
    const message = draftError(form);
    if (!message) return;
    event.preventDefault();
    event.stopPropagation();
    setError(form, message);
  };

  onBeforeRequest = (event) => {
    const form = mergeFormFrom(event);
    if (!form || form.method.toLowerCase() === "get") return;
    setPending(form, true);
    setError(form, "");
  };

  onAfterRequest = (event) => {
    const form = mergeFormFrom(event) || document.getElementById("watchlist-merge-form");
    if (form) setPending(form, false);
  };

  onAfterSwap = (event) => {
    const target = event.detail?.target;
    if (target?.id === "watchlist-browse") this.restoreChecks();
    openLoadedForm(target);
  };

  onFinished = () => {
    this.exit();
    document.getElementById("watchlist-merge-dialog").close();
  };

  enter() {
    this.setAttribute("data-selecting", "");
    this.querySelector("[data-merge-enter]")?.setAttribute("hidden", "");
    this.querySelector("[data-merge-cancel]")?.removeAttribute("hidden");
    this.querySelector("[data-merge-open]")?.removeAttribute("hidden");
    this.querySelector("[data-merge-totals]")?.setAttribute("hidden", "");
    this.querySelector("[data-merge-hint]")?.removeAttribute("hidden");
    this.renderCount();
  }

  exit() {
    this.selectedIds = [];
    this.removeAttribute("data-selecting");
    for (const box of this.querySelectorAll(".merge-toggle-input")) box.checked = false;
    this.querySelector("[data-merge-enter]")?.removeAttribute("hidden");
    this.querySelector("[data-merge-cancel]")?.setAttribute("hidden", "");
    this.querySelector("[data-merge-open]")?.setAttribute("hidden", "");
    this.querySelector("[data-merge-totals]")?.removeAttribute("hidden");
    this.querySelector("[data-merge-hint]")?.setAttribute("hidden", "");
    this.querySelector("[data-merge-title]").textContent = "My Lists";
  }

  toggle(box) {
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
    if (this.selectedIds.length < 2) return;
    const form = document.getElementById("watchlist-merge-form");
    if (!form) return;
    form.replaceChildren();
    this.selectedIds.forEach((id) => {
      const input = document.createElement("input");
      input.type = "hidden";
      input.name = "ids";
      input.value = id;
      form.append(input);
    });
    form.method = "get";
    form.setAttribute("action", "/v2/watchlists/merge");
    form.setAttribute("hx-get", "/v2/watchlists/merge");
    form.removeAttribute("hx-post");
    form.requestSubmit();
  }
}

customElements.define("watchlist-merge", WatchlistMerge);
