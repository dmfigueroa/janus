import { connectDialogSession } from "@janus/dialog-session";

const GENERIC_LINEUP_ERROR = "Could not save lineup changes. Please try again.";
const REFRESH_TARGET_IDS = new Set(["lineup-reorder", "lineups-list", "lineup-detail-shell"]);

function clearNameErrors(form, nameInput) {
  nameInput.removeAttribute("aria-invalid");
  nameInput.removeAttribute("aria-describedby");
  const nameError = form.querySelector("#lineup-name-error");
  if (nameError) nameError.textContent = "";
  const general = form.querySelector("[data-lineup-general-error]");
  if (general) {
    general.textContent = "";
    general.hidden = true;
  }
}

function attachEditorValidation(dialog, signal) {
  dialog.addEventListener(
    "submit",
    (event) => {
      const form = event.target;
      if (!(form instanceof HTMLFormElement) || !form.matches("[data-lineup-editor-form]")) return;
      const nameInput = form.querySelector("#lineup-name");
      if (!(nameInput instanceof HTMLInputElement) || nameInput.value.trim()) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      const nameError = form.querySelector("#lineup-name-error");
      if (nameError) nameError.textContent = "Enter a name for this lineup.";
      nameInput.setAttribute("aria-invalid", "true");
      nameInput.setAttribute("aria-describedby", "lineup-name-error");
      nameInput.focus();
    },
    { capture: true, signal },
  );

  dialog.addEventListener(
    "input",
    (event) => {
      const target = event.target;
      const form = target instanceof Element ? target.closest("[data-lineup-editor-form]") : null;
      if (form && target instanceof HTMLInputElement && target.id === "lineup-name") {
        clearNameErrors(form, target);
      }
    },
    { signal },
  );
}

function showDialogTransportError(form, xhr) {
  document.getElementById("request-error")?.setAttribute("hidden", "");
  const errorEl = form.querySelector("[data-lineup-general-error], [data-lineup-delete-error]");
  if (!errorEl) return;
  errorEl.textContent = xhr?.getResponseHeader("x-janus-message") || GENERIC_LINEUP_ERROR;
  errorEl.hidden = false;
}

function connectLineupDialog({ dialog, formId, openSelector, resolveFocusSelector, validateName }) {
  let candidateFocusSelector = null;
  let savedFocusSelector = null;
  const session = connectDialogSession({
    dialog,
    formId,
    openSelector,
    onOpen(opener) {
      candidateFocusSelector = resolveFocusSelector(opener);
    },
    isRefreshTarget: (target) => target instanceof Element && REFRESH_TARGET_IDS.has(target.id),
    onRefresh() {
      if (!savedFocusSelector) return;
      const selector = savedFocusSelector;
      savedFocusSelector = null;
      const next = document.querySelector(selector);
      if (next instanceof HTMLElement) next.focus();
    },
    validate: validateName ? attachEditorValidation : undefined,
  });
  if (!session) return null;
  document.addEventListener(
    "htmx:afterRequest",
    (event) => {
      const element = event.detail?.elt;
      const failedSave = element instanceof HTMLFormElement && element.id === formId;
      if (failedSave && !event.detail?.successful)
        showDialogTransportError(element, event.detail?.xhr);
    },
    { signal: session.signal },
  );
  return {
    signal: session.signal,
    closeAfterSave() {
      savedFocusSelector = candidateFocusSelector;
      session.closeAfterSave();
    },
  };
}

const editorSession = connectLineupDialog({
  dialog: document.getElementById("lineup-editor-dialog"),
  formId: "lineup-editor-form",
  openSelector: "[data-lineup-editor-open]",
  resolveFocusSelector: (opener) =>
    `[data-lineup-editor-open="${opener.dataset.lineupEditorOpen}"]`,
  validateName: true,
});
if (editorSession) {
  document.addEventListener("lineup-saved", editorSession.closeAfterSave, {
    signal: editorSession.signal,
  });
}

const deleteSession = connectLineupDialog({
  dialog: document.getElementById("lineup-delete-dialog"),
  formId: "lineup-delete-form",
  openSelector: "[data-lineup-delete-open]",
  resolveFocusSelector: () => '[data-lineup-editor-open="create"]',
});
if (deleteSession) {
  document.addEventListener("lineup-deleted", deleteSession.closeAfterSave, {
    signal: deleteSession.signal,
  });
}
