import { showNotification } from "@janus/notification";

class WatchlistDialog {
  returnFocus = null;
  pendingFocus = null;

  constructor(dialog) {
    this.dialog = dialog;
  }

  connect() {
    const events = new AbortController();
    const { signal } = events;
    document.addEventListener("click", this.onClick, { signal });
    document.addEventListener("watchlist-saved", this.onSaved, { signal });
    document.addEventListener("htmx:afterSwap", this.onSwap, { signal });
    document.addEventListener("htmx:afterSettle", this.onRefreshSettled, { signal });
    this.dialog.addEventListener("cancel", this.onCancel, { signal });
    this.dialog.addEventListener("close", this.restoreFocus, { signal });
    window.addEventListener("pagehide", () => events.abort(), { once: true });
  }

  onClick = (event) => {
    const target = event.target;
    if (!(target instanceof Element)) return;
    const opener = target.closest("[data-watchlist-dialog-open]");
    if (opener) {
      event.preventDefault();
      this.open(opener);
    }
  };

  onSaved = (event) => {
    const detail = event.detail;
    this.pendingFocus = {
      mode: detail?.mode || null,
      trigger: this.returnFocus?.dataset.watchlistDialogTrigger || null,
    };
    if (this.dialog.open) this.dialog.close();
    showNotification(detail?.message || "Changes saved.");
  };

  onSwap = (event) => {
    const target = event.detail?.target;
    if (!target || !this.dialog.open) return;
    const replacesForm = target.id === "watchlist-form";
    if (replacesForm || this.dialog.contains(target)) {
      this.dialog.querySelector("[autofocus]")?.focus();
    }
  };

  onRefreshSettled = (event) => {
    if (!this.pendingFocus || !this.isRefreshTarget(event.detail?.target)) return;
    const { mode, trigger } = this.pendingFocus;
    const triggerSelector = trigger
      ? `[data-watchlist-dialog-open="${mode}"][data-watchlist-dialog-trigger="${trigger}"]`
      : `[data-watchlist-dialog-open="${mode}"]`;
    this.focusTarget(document.querySelector(triggerSelector))?.focus();
    this.pendingFocus = null;
  };

  onCancel = (event) => {
    if (this.dialog.querySelector(".htmx-request")) event.preventDefault();
  };

  restoreFocus = () => {
    if (this.returnFocus?.isConnected) this.returnFocus.focus();
    this.returnFocus = null;
  };

  open(trigger) {
    if (this.dialog.open) return;
    this.resetForm();
    this.returnFocus = this.focusTarget(trigger);
    this.dialog.showModal();
  }

  focusTarget(opener) {
    if (!(opener instanceof Element)) return opener;
    const actions = opener.closest("[data-watchlist-actions]");
    return actions?.querySelector("[data-watchlist-actions-trigger]") || opener;
  }

  resetForm() {
    this.dialog.querySelector("#watchlist-form")?.reset();
    const error = this.dialog.querySelector("#watchlist-form-error");
    if (error) error.textContent = "";
    this.dialog.querySelector("#watchlist-name")?.removeAttribute("aria-invalid");
  }

  isRefreshTarget(target) {
    return target?.id === "watchlist-browse" || target?.matches?.(".watchlist");
  }
}

const watchlistDialogElement = document.getElementById("watchlist-dialog");
if (watchlistDialogElement) new WatchlistDialog(watchlistDialogElement).connect();
