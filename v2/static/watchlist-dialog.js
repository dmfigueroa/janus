function eventSource(event) {
  const source = event.detail?.elt ?? event.detail?.requestConfig?.elt ?? event.target;
  return source instanceof Element ? source : null;
}

class WatchlistDialog extends HTMLElement {
  returnFocus = null;
  pendingFocus = null;
  committedDefaults = null;
  notificationTimeout = 0;
  controller = null;

  connectedCallback() {
    this.controller?.abort();
    this.controller = new AbortController();
    const { signal } = this.controller;
    this.captureDefaults();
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
    window.clearTimeout(this.notificationTimeout);
    this.notificationTimeout = 0;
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
    this.showNotification(detail?.message || "Changes saved.");
  };

  onOobSwap = (event) => {
    const target = event.detail?.target ?? event.target;
    if (target instanceof Element && target.id === "watchlist-form" && !this.dialog?.open) {
      this.captureDefaults();
    }
  };

  onSwap = (event) => {
    const target = event.detail?.target;
    if (!target) return;
    const replacesForm = target.id === "watchlist-form";
    if (!this.dialog?.open) {
      if (replacesForm) this.captureDefaults();
      return;
    }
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

  captureDefaults() {
    const form = this.form;
    if (!form) return;
    const error = form.querySelector("#watchlist-form-error");
    if (error?.textContent?.trim()) return;
    const checkedOrderMode =
      form.querySelector('input[name="itemOrderMode"]:checked')?.value ?? null;
    this.committedDefaults = {
      name: form.querySelector("#watchlist-name")?.value ?? "",
      description: form.querySelector("#watchlist-description")?.value ?? "",
      itemOrderMode: checkedOrderMode,
    };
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
    form.reset();
    if (this.committedDefaults) {
      const nameInput = form.querySelector("#watchlist-name");
      if (nameInput) nameInput.value = this.committedDefaults.name;
      const descriptionInput = form.querySelector("#watchlist-description");
      if (descriptionInput) descriptionInput.value = this.committedDefaults.description;
      if (this.committedDefaults.itemOrderMode !== null) {
        form.querySelectorAll('input[name="itemOrderMode"]').forEach((radio) => {
          radio.checked = radio.value === this.committedDefaults.itemOrderMode;
        });
      }
    }
    const error = form.querySelector("#watchlist-form-error");
    if (error) error.textContent = "";
    form.removeAttribute("aria-describedby");
    form.querySelector("#watchlist-name")?.removeAttribute("aria-invalid");
  }

  isRefreshTarget(target) {
    return target?.id === "watchlist-browse" || target?.matches?.(".watchlist");
  }

  showNotification(message) {
    const notification = document.getElementById("notification");
    if (!notification) return;
    notification.textContent = message;
    notification.removeAttribute("hidden");
    window.clearTimeout(this.notificationTimeout);
    this.notificationTimeout = window.setTimeout(() => {
      notification.setAttribute("hidden", "");
    }, 4000);
  }
}

if (!customElements.get("watchlist-dialog")) {
  customElements.define("watchlist-dialog", WatchlistDialog);
}
