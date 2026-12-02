import { showNotification } from "@janus/notifications";

function eventSource(event) {
  const source = event.detail?.elt ?? event.detail?.requestConfig?.elt ?? event.target;
  return source instanceof Element ? source : null;
}

class WatchlistDialog extends HTMLElement {
  returnFocus = null;
  pendingFocus = null;
  committedFormMarkup = null;
  hasValidationSwap = false;
  controller = null;

  connectedCallback() {
    this.controller?.abort();
    this.controller = new AbortController();
    const { signal } = this.controller;
    this.captureCommittedForm();
    document.addEventListener("click", this.onClick, { signal });
    document.addEventListener("watchlist-saved", this.onSaved, { signal });
    document.addEventListener("htmx:afterSwap", this.onSwap, { signal });
    document.addEventListener("htmx:oobAfterSwap", this.onOobSwap, { signal });
    document.addEventListener("htmx:afterSettle", this.onRefreshSettled, { signal });
    document.addEventListener("htmx:abort", this.onAbort, { signal });
    document.addEventListener("htmx:sendAbort", this.onAbort, { signal });
    document.addEventListener("htmx:responseError", this.onRefreshError, { signal });
    document.addEventListener("htmx:sendError", this.onRefreshError, { signal });
    this.dialog?.addEventListener("cancel", this.onCancel, { signal });
    this.dialog?.addEventListener("close", this.restoreFocus, { signal });
  }

  disconnectedCallback() {
    this.controller?.abort();
    this.controller = null;
    this.returnFocus = null;
    this.pendingFocus = null;
  }

  get dialog() {
    return this.querySelector("dialog");
  }

  get form() {
    return this.querySelector("#watchlist-form");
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
    if (this.dialog?.open) this.dialog.close();
    showNotification(detail?.message || "Changes saved.");
  };

  onOobSwap = (event) => {
    const target = event.detail?.target ?? event.target;
    if (target instanceof Element && target.id === "watchlist-form") {
      this.captureCommittedForm();
    }
  };

  onSwap = (event) => {
    const target = event.detail?.target;
    if (!target) return;
    const replacesForm = target.id === "watchlist-form";
    if (replacesForm) {
      if (this.hasFormError()) this.hasValidationSwap = true;
      else this.captureCommittedForm();
    }
    if (!this.dialog?.open) return;
    if (replacesForm || this.dialog.contains(target)) {
      this.dialog.querySelector("[autofocus]")?.focus();
    }
  };

  onAbort = (event) => {
    const source = eventSource(event);
    if (!source) return;
    if (source.id === "watchlist-refresh") {
      this.pendingFocus = null;
      return;
    }
    if (source.id !== "watchlist-form" && !this.contains(source)) return;
    this.clearPendingState();
  };

  onRefreshError = (event) => {
    if (eventSource(event)?.id === "watchlist-refresh") {
      this.pendingFocus = null;
    }
  };

  onRefreshSettled = (event) => {
    if (!this.pendingFocus || !this.isRefreshTarget(event.detail?.target)) return;
    const { mode, trigger } = this.pendingFocus;
    this.pendingFocus = null;
    if (!mode) return;
    const escapedMode = CSS.escape(mode);
    const triggerSelector = trigger
      ? `[data-watchlist-dialog-open="${escapedMode}"][data-watchlist-dialog-trigger="${CSS.escape(trigger)}"]`
      : `[data-watchlist-dialog-open="${escapedMode}"]`;
    this.focusTarget(document.querySelector(triggerSelector))?.focus();
  };

  onCancel = (event) => {
    if (this.dialog?.querySelector(".htmx-request")) event.preventDefault();
  };

  restoreFocus = () => {
    if (this.returnFocus?.isConnected) this.returnFocus.focus();
    this.returnFocus = null;
  };

  open(trigger) {
    const dialog = this.dialog;
    if (!dialog || dialog.open) return;
    this.clearPendingState();
    this.resetForm();
    this.returnFocus = this.focusTarget(trigger);
    dialog.showModal();
  }

  focusTarget(opener) {
    if (!(opener instanceof Element)) return opener;
    const actions = opener.closest("[data-watchlist-actions]");
    return actions?.querySelector("[data-watchlist-actions-trigger]") || opener;
  }

  hasFormError() {
    return Boolean(this.form?.querySelector("#watchlist-form-error")?.textContent?.trim());
  }

  captureCommittedForm() {
    const form = this.form;
    if (!form || this.hasFormError()) return;
    this.committedFormMarkup = form.innerHTML;
    this.hasValidationSwap = false;
  }

  clearPendingState() {
    const dialog = this.dialog;
    if (!dialog) return;
    dialog.removeAttribute("aria-busy");
    this.form?.removeAttribute("aria-busy");
    this.form?.classList.remove("htmx-request");
    dialog.querySelector("#watchlist-form-pending")?.classList.remove("htmx-request");
    dialog.querySelectorAll("button").forEach((button) => {
      button.disabled = false;
    });
  }

  resetForm() {
    const form = this.form;
    if (!form) return;
    if ((this.hasValidationSwap || this.hasFormError()) && this.committedFormMarkup !== null) {
      form.innerHTML = this.committedFormMarkup;
      this.hasValidationSwap = false;
    } else {
      form.reset();
    }
    form.removeAttribute("aria-describedby");
  }

  isRefreshTarget(target) {
    return target?.id === "watchlist-browse" || target?.matches?.(".watchlist");
  }
}

if (!customElements.get("watchlist-dialog")) {
  customElements.define("watchlist-dialog", WatchlistDialog);
}
