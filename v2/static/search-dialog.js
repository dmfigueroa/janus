import { bindWatchlistComboboxes } from "@janus/search-watchlist-combobox";

const GENERIC_CUSTOM_ERROR = "Unable to create custom item. Please try again.";
let returnFocus = null;
let customReturnFocus = null;

function searchDialog() {
  const dialog = document.querySelector("#search-dialog");
  return dialog instanceof HTMLDialogElement ? dialog : null;
}

function customDialog() {
  const dialog = document.querySelector("#custom-item-dialog");
  return dialog instanceof HTMLDialogElement ? dialog : null;
}

function bindDialog(dialog) {
  if (dialog.dataset.searchBound === "true") return;
  dialog.dataset.searchBound = "true";
  dialog.addEventListener("close", onClose);
  dialog.addEventListener("cancel", onCancel);
}

function bindCustomDialog(dialog) {
  if (dialog.dataset.customBound === "true") return;
  dialog.dataset.customBound = "true";
  dialog.addEventListener("close", onCustomClose);
  dialog.addEventListener("cancel", onCancel);
}

function resetCustomForm(dialog) {
  const titleInput = dialog.querySelector("#custom-item-title");
  const typeSelect = dialog.querySelector("#custom-item-type");
  const yearInput = dialog.querySelector("#custom-item-year");
  const overviewInput = dialog.querySelector("#custom-item-overview");
  if (titleInput instanceof HTMLInputElement) {
    titleInput.value = "";
    titleInput.removeAttribute("aria-invalid");
    titleInput.removeAttribute("aria-describedby");
  }
  if (typeSelect instanceof HTMLSelectElement) typeSelect.value = "movie";
  if (yearInput instanceof HTMLInputElement) {
    yearInput.value = "";
    yearInput.removeAttribute("aria-invalid");
    yearInput.removeAttribute("aria-describedby");
  }
  if (overviewInput instanceof HTMLTextAreaElement) overviewInput.value = "";
  const titleError = dialog.querySelector("#custom-item-title-error");
  const yearError = dialog.querySelector("#custom-item-year-error");
  const formError = dialog.querySelector("#custom-item-form-error");
  if (titleError instanceof HTMLElement) titleError.textContent = "";
  if (yearError instanceof HTMLElement) yearError.textContent = "";
  if (formError instanceof HTMLElement) formError.textContent = "";
}

function openCustomDialog(trigger) {
  const dialog = customDialog();
  if (!dialog || dialog.open) return;
  bindCustomDialog(dialog);
  resetCustomForm(dialog);
  customReturnFocus = trigger instanceof HTMLElement ? trigger : null;
  dialog.showModal();
  const titleInput = dialog.querySelector("#custom-item-title");
  if (titleInput instanceof HTMLElement) titleInput.focus();
}

function syncInsertion(dialog) {
  const value = dialog.querySelector("#search-watchlist");
  const fieldset = dialog.querySelector("#search-insertion");
  const submit = dialog.querySelector(".search-add-submit");
  const selected = value instanceof HTMLInputElement && value.value !== "";
  if (submit instanceof HTMLButtonElement) submit.disabled = !selected;
  if (!(value instanceof HTMLInputElement) || !(fieldset instanceof HTMLFieldSetElement)) return;
  const custom = selected && value.dataset.order === "custom";
  fieldset.dataset.custom = custom ? "true" : "false";
  fieldset.hidden = !custom;
  fieldset.disabled = !custom;
  if (custom) return;
  const beginning = fieldset.querySelector("input[value='beginning']");
  const end = fieldset.querySelector("input[value='end']");
  if (beginning instanceof HTMLInputElement) beginning.checked = false;
  if (end instanceof HTMLInputElement) end.checked = false;
}

function onClick(event) {
  const target = event.target;
  if (!(target instanceof Element)) return;
  const opener = target.closest("[data-custom-item-open]");
  if (!opener) return;
  event.preventDefault();
  openCustomDialog(opener);
}

const CUSTOM_FIELD_ERROR_IDS = {
  "custom-item-title": "custom-item-title-error",
  "custom-item-year": "custom-item-year-error",
};

function onInput(event) {
  const target = event.target;
  if (!(target instanceof HTMLInputElement)) return;
  const dialog = customDialog();
  if (!dialog || !dialog.contains(target)) return;
  const errorId = CUSTOM_FIELD_ERROR_IDS[target.id] ?? null;
  if (!errorId) return;
  target.removeAttribute("aria-invalid");
  target.removeAttribute("aria-describedby");
  const error = dialog.querySelector(`#${errorId}`);
  if (error instanceof HTMLElement) error.textContent = "";
  const formError = dialog.querySelector("#custom-item-form-error");
  if (formError instanceof HTMLElement) formError.textContent = "";
}

function onTransportError(event) {
  const source = event.detail?.elt;
  if (!(source instanceof Element) || !source.closest("#custom-item-form")) return;
  const dialog = customDialog();
  if (!dialog?.open) return;
  const formError = dialog.querySelector("#custom-item-form-error");
  if (formError instanceof HTMLElement) formError.textContent = GENERIC_CUSTOM_ERROR;
}

function onSwap(event) {
  const target = event.detail?.target;
  if (!(target instanceof Element)) return;
  if (target.id === "custom-item-form") {
    const dialog = customDialog();
    if (!dialog || !dialog.open) return;
    const focus =
      dialog.querySelector('[aria-invalid="true"]') ?? dialog.querySelector("[autofocus]");
    if (focus instanceof HTMLElement) focus.focus();
    return;
  }
  if (target.id !== "search-dialog") return;
  const dialog = searchDialog();
  if (!dialog) return;
  bindDialog(dialog);
  bindWatchlistComboboxes(dialog, () => syncInsertion(dialog));
  if (!dialog.open) {
    if (!returnFocus) {
      returnFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    }
    dialog.showModal();
  }
  syncInsertion(dialog);
  const focus = dialog.querySelector("[autofocus]");
  if (focus instanceof HTMLElement) focus.focus();
}

function onCustomCreated() {
  const dialog = customDialog();
  returnFocus = customReturnFocus;
  customReturnFocus = null;
  if (dialog?.open) dialog.close();
}

function onChange(event) {
  const target = event.target;
  if (!(target instanceof HTMLInputElement) || target.id !== "search-watchlist") return;
  const dialog = searchDialog();
  if (dialog) syncInsertion(dialog);
}

function prefersReducedMotion() {
  return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

function onAdded(event) {
  const dialog = searchDialog();
  if (dialog?.open) dialog.close();
  const notification = document.querySelector("#notification");
  if (!(notification instanceof HTMLElement)) return;
  const message = event.detail?.message;
  notification.textContent =
    typeof message === "string" && message.length > 0 ? message : "Added to watchlist";
  notification.hidden = false;
  if (prefersReducedMotion() || typeof notification.animate !== "function") return;
  notification.animate(
    [
      { opacity: 0, transform: "translateY(100%)" },
      { opacity: 1, transform: "translateY(0)" },
    ],
    {
      duration: 200,
      easing: "cubic-bezier(0.23, 1, 0.32, 1)",
      fill: "both",
    },
  );
}

function onClose() {
  if (returnFocus?.isConnected) returnFocus.focus();
  returnFocus = null;
}

function onCustomClose() {
  const dialog = customDialog();
  if (dialog?.open) return;
  if (customReturnFocus?.isConnected) customReturnFocus.focus();
  customReturnFocus = null;
}

function onCancel(event) {
  const dialog = event.currentTarget;
  if (dialog instanceof HTMLDialogElement && dialog.querySelector(".htmx-request")) {
    event.preventDefault();
  }
}

const listener = new AbortController();
document.addEventListener("click", onClick, { signal: listener.signal });
document.addEventListener("input", onInput, { signal: listener.signal });
document.addEventListener("htmx:afterSwap", onSwap, { signal: listener.signal });
document.addEventListener("htmx:responseError", onTransportError, { signal: listener.signal });
document.addEventListener("htmx:sendError", onTransportError, { signal: listener.signal });
document.addEventListener("change", onChange, { signal: listener.signal });
document.addEventListener("custom-item-created", onCustomCreated, { signal: listener.signal });
document.addEventListener("search-added", onAdded, { signal: listener.signal });
window.addEventListener("pagehide", () => listener.abort(), { once: true });
