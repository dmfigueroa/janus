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

function isDialogSwapTarget(dialog, formId, target) {
  return target instanceof Element && (target.id === formId || dialog.contains(target));
}

function connectLineupDialog({ dialog, formId, openSelector, resolveFocusSelector, validateName }) {
  if (!(dialog instanceof HTMLDialogElement)) return null;
  const events = new AbortController();
  const { signal } = events;
  let returnFocus = null;
  let candidateFocusSelector = null;
  let savedFocusSelector = null;
  let opening = false;

  document.addEventListener(
    "click",
    (event) => {
      const opener = event.target instanceof Element ? event.target.closest(openSelector) : null;
      if (!opener) return;
      returnFocus = opener;
      candidateFocusSelector = resolveFocusSelector(opener);
      opening = true;
    },
    { signal },
  );

  document.addEventListener(
    "htmx:afterSwap",
    (event) => {
      if (!isDialogSwapTarget(dialog, formId, event.detail?.target)) return;
      if (opening && !dialog.open) {
        opening = false;
        dialog.showModal();
      }
      if (dialog.open) dialog.querySelector("[autofocus]")?.focus();
    },
    { signal },
  );

  document.addEventListener(
    "htmx:afterRequest",
    (event) => {
      const elt = event.detail?.elt;
      if (elt instanceof HTMLFormElement && elt.id === formId && !event.detail?.successful) {
        showDialogTransportError(elt, event.detail?.xhr);
      }
    },
    { signal },
  );

  document.addEventListener(
    "htmx:afterSettle",
    (event) => {
      const target = event.detail?.target;
      if (!savedFocusSelector || !(target instanceof Element)) return;
      if (!REFRESH_TARGET_IDS.has(target.id)) return;
      const next = document.querySelector(savedFocusSelector);
      savedFocusSelector = null;
      if (next instanceof HTMLElement) next.focus();
    },
    { signal },
  );

  dialog.addEventListener(
    "cancel",
    (event) => {
      if (dialog.querySelector(".htmx-request")) event.preventDefault();
    },
    { signal },
  );

  dialog.addEventListener(
    "close",
    () => {
      if (!savedFocusSelector && returnFocus?.isConnected) returnFocus.focus();
      returnFocus = null;
      candidateFocusSelector = null;
    },
    { signal },
  );

  if (validateName) attachEditorValidation(dialog, signal);
  window.addEventListener("pagehide", () => events.abort(), { once: true });

  return {
    signal,
    closeAfterSave: () => {
      savedFocusSelector = candidateFocusSelector;
      if (dialog.open) dialog.close();
    },
  };
}

const editorController = connectLineupDialog({
  dialog: document.getElementById("lineup-editor-dialog"),
  formId: "lineup-editor-form",
  openSelector: "[data-lineup-editor-open]",
  resolveFocusSelector: (opener) =>
    `[data-lineup-editor-open="${opener.dataset.lineupEditorOpen}"]`,
  validateName: true,
});
if (editorController) {
  document.addEventListener("lineup-saved", editorController.closeAfterSave, {
    signal: editorController.signal,
  });
}

const deleteController = connectLineupDialog({
  dialog: document.getElementById("lineup-delete-dialog"),
  formId: "lineup-delete-form",
  openSelector: "[data-lineup-delete-open]",
  resolveFocusSelector: () => '[data-lineup-editor-open="create"]',
});
if (deleteController) {
  document.addEventListener("lineup-deleted", deleteController.closeAfterSave, {
    signal: deleteController.signal,
  });
}
