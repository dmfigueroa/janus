export const GENERIC_LINEUP_ERROR = "Could not save lineup changes. Please try again.";

export function applyEditorFilters(form) {
  const search = (form.querySelector("[data-lineup-search]")?.value || "").toLowerCase();
  const selectedOnly = Boolean(form.querySelector("[data-lineup-selected-only]")?.checked);
  const choices = [...form.querySelectorAll("[data-lineup-choice]")];
  let selectedCount = 0;
  let visibleCount = 0;
  for (const choice of choices) {
    const checked = Boolean(choice.querySelector("[data-lineup-choice-input]")?.checked);
    if (checked) selectedCount += 1;
    choice.classList.toggle("is-selected", checked);
    const visible =
      (!search || (choice.dataset.choiceName || "").toLowerCase().includes(search)) &&
      (!selectedOnly || checked);
    choice.hidden = !visible;
    if (visible) visibleCount += 1;
  }
  const counter = form.querySelector("[data-lineup-selected-count]");
  if (counter) counter.textContent = `${selectedCount} selected`;
  const noMatches = form.querySelector("[data-lineup-no-matches]");
  if (noMatches) noMatches.hidden = choices.length === 0 || visibleCount > 0;
  const addLater = form.querySelector("[data-lineup-add-later]");
  if (addLater) addLater.hidden = selectedCount > 0;
}

export function clearEditorErrors(form, nameInput) {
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

export function setLineupFormBusy(form, busy) {
  const submit = form.querySelector("[data-lineup-editor-submit], [data-lineup-delete-submit]");
  if (submit) {
    submit.textContent = busy
      ? submit.dataset.busyLabel || "Saving…"
      : submit.dataset.idleLabel || "";
  }
  const status = form.querySelector("[data-lineup-saving-status]");
  if (status) status.textContent = busy ? "Saving lineup" : "";
  const footer = form.querySelector("[data-lineup-delete-footer]");
  if (footer) footer.setAttribute("aria-busy", busy ? "true" : "false");
  form.querySelectorAll("input, button").forEach((control) => {
    control.disabled = busy;
  });
}

export function createLineupSortable(list, onDrop) {
  if (!list || typeof window.Sortable !== "function") return null;
  const reduced = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
  return window.Sortable.create(list, {
    animation: reduced ? 0 : 150,
    handle: ".lineup-drag-handle",
    draggable: "li[data-lineup-ref]",
    delay: 180,
    delayOnTouchOnly: true,
    touchStartThreshold: 5,
    onEnd: (event) => {
      if (event.oldIndex !== event.newIndex && event.newIndex != null) {
        onDrop(event.item, event.newIndex);
      }
    },
  });
}

export function dispatchLineupHtmx(source, trigger, values) {
  if (values) source.setAttribute("hx-vals", JSON.stringify(values));
  return new Promise((resolve, reject) => {
    source.addEventListener(
      "htmx:afterRequest",
      (event) => {
        if (values) source.removeAttribute("hx-vals");
        if (event.detail?.successful) resolve();
        else {
          const message = event.detail?.xhr?.getResponseHeader("x-janus-message");
          reject(new Error(message || GENERIC_LINEUP_ERROR));
        }
      },
      { once: true },
    );
    source.dispatchEvent(new CustomEvent(trigger, { bubbles: true }));
  });
}

export function restoreManageRowFocus(root, pendingFocus) {
  if (!pendingFocus) return;
  const { key, kind } = pendingFocus;
  const row = key ? root.querySelector(`li[data-lineup-key="${key}"]`) : null;
  if (!row) return;
  const selector =
    kind === "show"
      ? "[data-lineup-enable]"
      : kind === "up"
        ? '[data-lineup-move="-1"]:not(:disabled), [data-lineup-move="1"]:not(:disabled), [data-lineup-drag-handle]'
        : kind === "down"
          ? '[data-lineup-move="1"]:not(:disabled), [data-lineup-move="-1"]:not(:disabled), [data-lineup-drag-handle]'
          : "[data-lineup-drag-handle]";
  row.querySelector(selector)?.focus({ preventScroll: true });
}
