import {
  GENERIC_LINEUP_ERROR,
  applyEditorFilters,
  clearEditorErrors,
  setLineupFormBusy,
} from "@janus/lineups-helpers";

class LineupDialogs {
  returnFocus = null;
  candidateFocusSelector = null;
  savedFocusSelector = null;
  openingDialog = null;

  constructor(editorDialog, deleteDialog) {
    this.editorDialog = editorDialog;
    this.deleteDialog = deleteDialog;
  }
  connect() {
    document.addEventListener("click", this.onClick);
    document.addEventListener("input", this.onInput);
    document.addEventListener("change", this.onChange);
    document.addEventListener("keydown", this.onKeydown);
    document.addEventListener("submit", this.onSubmit, true);
    document.addEventListener("lineup-saved", this.onSaved);
    document.addEventListener("lineup-deleted", this.onDeleted);
    document.addEventListener("htmx:beforeRequest", this.onBeforeRequest);
    document.addEventListener("htmx:afterRequest", this.onAfterRequest);
    document.addEventListener("htmx:afterSwap", this.onAfterSwap);
    document.addEventListener("htmx:afterSettle", this.onAfterSettle);
    this.editorDialog?.addEventListener("cancel", this.onCancel);
    this.editorDialog?.addEventListener("close", this.onClose);
    this.deleteDialog?.addEventListener("cancel", this.onCancel);
    this.deleteDialog?.addEventListener("close", this.onClose);
    window.addEventListener("pagehide", this.disconnect, { once: true });
  }
  disconnect = () => {
    document.removeEventListener("click", this.onClick);
    document.removeEventListener("input", this.onInput);
    document.removeEventListener("change", this.onChange);
    document.removeEventListener("keydown", this.onKeydown);
    document.removeEventListener("submit", this.onSubmit, true);
    document.removeEventListener("lineup-saved", this.onSaved);
    document.removeEventListener("lineup-deleted", this.onDeleted);
    document.removeEventListener("htmx:beforeRequest", this.onBeforeRequest);
    document.removeEventListener("htmx:afterRequest", this.onAfterRequest);
    document.removeEventListener("htmx:afterSwap", this.onAfterSwap);
    document.removeEventListener("htmx:afterSettle", this.onAfterSettle);
    this.editorDialog?.removeEventListener("cancel", this.onCancel);
    this.editorDialog?.removeEventListener("close", this.onClose);
    this.deleteDialog?.removeEventListener("cancel", this.onCancel);
    this.deleteDialog?.removeEventListener("close", this.onClose);
    window.removeEventListener("pagehide", this.disconnect);
  };
  onClick = (event) => {
    const target = event.target;
    if (!(target instanceof Element)) return;
    const editorOpener = target.closest("[data-lineup-editor-open]");
    if (editorOpener) {
      this.returnFocus = editorOpener;
      this.candidateFocusSelector = `[data-lineup-editor-open="${editorOpener.dataset.lineupEditorOpen}"]`;
      this.openingDialog = this.editorDialog;
      return;
    }
    const deleteOpener = target.closest("[data-lineup-delete-open]");
    if (deleteOpener) {
      this.returnFocus = deleteOpener;
      this.candidateFocusSelector = '[data-lineup-editor-open="create"]';
      this.openingDialog = this.deleteDialog;
      return;
    }
    if (target.closest("[data-lineup-clear-filters]")) {
      const form = target.closest("[data-lineup-editor-form]");
      if (!form) return;
      const search = form.querySelector("[data-lineup-search]");
      const selectedOnly = form.querySelector("[data-lineup-selected-only]");
      if (search) search.value = "";
      if (selectedOnly) selectedOnly.checked = false;
      applyEditorFilters(form);
    }
  };
  onInput = (event) => {
    const target = event.target;
    const form = target instanceof Element ? target.closest("[data-lineup-editor-form]") : null;
    if (!form) return;
    if (target.id === "lineup-name") clearEditorErrors(form, target);
    else if (target.matches("[data-lineup-search]")) applyEditorFilters(form);
  };
  onChange = (event) => {
    const target = event.target;
    const form = target instanceof Element ? target.closest("[data-lineup-editor-form]") : null;
    if (form && target.matches("[data-lineup-selected-only], [data-lineup-choice-input]")) {
      applyEditorFilters(form);
    }
  };
  onKeydown = (event) => {
    if (
      event.key === "Enter" &&
      event.target instanceof Element &&
      event.target.matches("[data-lineup-search]")
    ) {
      event.preventDefault();
    }
  };
  onSubmit = (event) => {
    const form = event.target;
    if (!(form instanceof HTMLFormElement) || !form.matches("[data-lineup-editor-form]")) return;
    const nameInput = form.querySelector("#lineup-name");
    if (nameInput && !nameInput.value.trim()) {
      event.preventDefault();
      event.stopImmediatePropagation();
      const nameError = form.querySelector("#lineup-name-error");
      if (nameError) nameError.textContent = "Enter a name for this lineup.";
      nameInput.setAttribute("aria-invalid", "true");
      nameInput.setAttribute("aria-describedby", "lineup-name-error");
      nameInput.focus();
    }
  };
  onBeforeRequest = (event) => {
    const elt = event.detail?.elt;
    if (
      elt instanceof HTMLFormElement &&
      elt.matches("[data-lineup-editor-form], [data-lineup-delete-form]")
    ) {
      setLineupFormBusy(elt, true);
    }
  };
  onAfterRequest = (event) => {
    const elt = event.detail?.elt;
    if (
      !(elt instanceof HTMLFormElement) ||
      !elt.matches("[data-lineup-editor-form], [data-lineup-delete-form]") ||
      event.detail?.successful
    ) {
      return;
    }
    document.getElementById("request-error")?.setAttribute("hidden", "");
    setLineupFormBusy(elt, false);
    const errorEl = elt.querySelector("[data-lineup-general-error], [data-lineup-delete-error]");
    if (errorEl) {
      errorEl.textContent =
        event.detail?.xhr?.getResponseHeader("x-janus-message") || GENERIC_LINEUP_ERROR;
      errorEl.hidden = false;
    }
  };
  onAfterSwap = (event) => {
    const target = event.detail?.target;
    if (!(target instanceof Element)) return;
    const dialog =
      target.id === "lineup-editor-form"
        ? this.editorDialog
        : target.id === "lineup-delete-form"
          ? this.deleteDialog
          : target.closest("dialog");
    if (!dialog || (dialog !== this.editorDialog && dialog !== this.deleteDialog)) return;
    if (this.openingDialog === dialog && !dialog.open) {
      this.openingDialog = null;
      dialog.showModal();
    }
    if (dialog.open) dialog.querySelector("[autofocus]")?.focus();
  };
  onSaved = () => {
    this.savedFocusSelector = this.candidateFocusSelector;
    if (this.editorDialog?.open) this.editorDialog.close();
  };
  onDeleted = () => {
    this.savedFocusSelector = this.candidateFocusSelector;
    if (this.deleteDialog?.open) this.deleteDialog.close();
  };
  onAfterSettle = (event) => {
    const target = event.detail?.target;
    if (!this.savedFocusSelector || !(target instanceof Element)) return;
    if (target.id !== "lineups-list" && target.id !== "lineup-detail-shell") return;
    const next = document.querySelector(this.savedFocusSelector);
    this.savedFocusSelector = null;
    if (next instanceof HTMLElement) next.focus();
  };
  onCancel = (event) => {
    if (
      event.currentTarget instanceof HTMLDialogElement &&
      event.currentTarget.querySelector(".htmx-request")
    ) {
      event.preventDefault();
    }
  };
  onClose = () => {
    if (!this.savedFocusSelector && this.returnFocus?.isConnected) this.returnFocus.focus();
    this.returnFocus = null;
    this.candidateFocusSelector = null;
  };
}

const editorDialog = document.getElementById("lineup-editor-dialog");
const deleteDialog = document.getElementById("lineup-delete-dialog");
if (editorDialog || deleteDialog) new LineupDialogs(editorDialog, deleteDialog).connect();
