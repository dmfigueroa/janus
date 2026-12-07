const COMPACT_MEDIA = "(max-width: 53.99rem)";

function syncLineupQuery(key) {
  const nextUrl = new URL(window.location.href);
  if (key) nextUrl.searchParams.set("lineup", key);
  else nextUrl.searchParams.delete("lineup");
  window.history.replaceState(null, "", nextUrl);
}

class WatchNowBrowser extends HTMLElement {
  #events = null;
  #lastSelectedKey = "";

  connectedCallback() {
    this.#events = new AbortController();
    const { signal } = this.#events;
    this.addEventListener("click", this.onClick, { signal });
    const pressed = this.querySelector('[data-watch-now-pick][aria-pressed="true"]');
    if (pressed instanceof HTMLElement) {
      this.#lastSelectedKey = pressed.dataset.watchNowPick || "";
    }
  }

  disconnectedCallback() {
    this.#events?.abort();
    this.#events = null;
  }

  onClick = (event) => {
    if (!(event.target instanceof Element)) return;
    const pick = event.target.closest("[data-watch-now-pick]");
    if (pick instanceof HTMLElement && this.contains(pick)) {
      this.selectLineup(pick.dataset.watchNowPick || "");
      return;
    }
    const back = event.target.closest("[data-watch-now-back]");
    if (back && this.contains(back)) this.showPicker();
  };

  selectLineup(key) {
    if (!key) return;
    this.#lastSelectedKey = key;
    for (const button of this.querySelectorAll("[data-watch-now-pick]")) {
      button.setAttribute("aria-pressed", String(button.dataset.watchNowPick === key));
    }
    const activeStage = this.activateStage(key);
    this.dataset.mobileView = "stage";
    syncLineupQuery(key);
    this.focusCompactHeading(activeStage);
  }

  activateStage(key) {
    let activeStage = null;
    for (const stage of this.querySelectorAll("[data-watch-now-stage]")) {
      const matches = stage.dataset.watchNowStage === key;
      stage.hidden = !matches;
      if (matches) activeStage = stage;
    }
    return activeStage;
  }

  focusCompactHeading(stage) {
    if (!window.matchMedia?.(COMPACT_MEDIA).matches) return;
    stage?.querySelector(".lineup-heading")?.focus();
  }

  showPicker() {
    this.dataset.mobileView = "picker";
    syncLineupQuery("");
    const activeButton = this.querySelector(
      `[data-watch-now-pick="${CSS.escape(this.#lastSelectedKey)}"]`,
    );
    if (activeButton instanceof HTMLElement) activeButton.focus();
  }
}

customElements.define("watch-now-browser", WatchNowBrowser);
