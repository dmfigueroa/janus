import { createPageController } from "@janus/page-events";

const storageKey = "janus.watchlist.view";

function savedView() {
  try {
    return localStorage.getItem(storageKey) === "reel" ? "reel" : "index";
  } catch {
    return "index";
  }
}

let view = savedView();

class WatchlistView extends HTMLElement {
  #events;

  connectedCallback() {
    this.#events = new AbortController();
    const { signal } = this.#events;
    this.render();
    this.addEventListener("click", this.choose, { signal });
  }

  disconnectedCallback() {
    this.#events.abort();
  }

  choose({ target }) {
    if (!(target instanceof HTMLButtonElement)) return;
    view = target.value;
    this.render();
    try {
      localStorage.setItem(storageKey, view);
    } catch {
      return;
    }
  }

  render() {
    this.querySelectorAll("button").forEach((button) => {
      button.setAttribute("aria-pressed", String(button.value === view));
    });
  }
}

function toggleIndex({ target }) {
  const button = target instanceof Element ? target.closest(".index-pick") : null;
  if (!button) return;
  const expanded = button.getAttribute("aria-expanded") !== "true";
  button.setAttribute("aria-expanded", String(expanded));
  const panelId = button.getAttribute("aria-controls");
  const panel = panelId ? document.getElementById(panelId) : null;
  if (panel) panel.inert = !expanded;
}

function openReel({ detail, target }) {
  if (view !== "reel" || target.id !== "queue-focus") return;
  if (detail.requestConfig?.elt?.matches(".queue-pick")) {
    target.querySelector("dialog")?.showModal();
  }
}

const { signal } = createPageController();
customElements.define("watchlist-view", WatchlistView);
document.addEventListener("click", toggleIndex, { signal });
document.addEventListener("htmx:afterSwap", openReel, { signal });
