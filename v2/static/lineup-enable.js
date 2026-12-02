const GENERIC_LINEUP_ERROR = "Could not save lineup changes. Please try again.";

function rollbackEnable(form, xhr) {
  document.getElementById("request-error")?.setAttribute("hidden", "");
  const checkbox = form.querySelector("[data-lineup-enable]");
  if (checkbox instanceof HTMLInputElement) checkbox.checked = !checkbox.checked;
  const rowError = form.closest(".lineup-manage-row")?.querySelector("[data-lineup-row-error]");
  if (!rowError) return;
  const message = xhr?.getResponseHeader("x-janus-message") || GENERIC_LINEUP_ERROR;
  Object.assign(rowError, { textContent: message, hidden: false });
}

function connectLineupEnable(root) {
  if (!root) return;
  const events = new AbortController();
  const { signal } = events;
  let pendingKey = null;

  root.addEventListener(
    "change",
    (event) => {
      const input = event.target;
      if (!(input instanceof HTMLInputElement) || !input.matches("[data-lineup-enable]")) return;
      const rowError = input
        .closest(".lineup-manage-row")
        ?.querySelector("[data-lineup-row-error]");
      if (rowError) Object.assign(rowError, { textContent: "", hidden: true });
      pendingKey = input.closest("li[data-lineup-key]")?.dataset.lineupKey ?? null;
    },
    { signal },
  );

  document.addEventListener(
    "htmx:afterSwap",
    (event) => {
      if (!pendingKey || event.detail?.target !== root) return;
      const key = pendingKey;
      pendingKey = null;
      root
        .querySelector(`li[data-lineup-key="${key}"] [data-lineup-enable]`)
        ?.focus({ preventScroll: true });
    },
    { signal },
  );

  document.addEventListener(
    "htmx:afterRequest",
    (event) => {
      const form = event.detail?.elt;
      if (!(form instanceof HTMLFormElement) || !form.matches("[data-lineup-enable-form]")) return;
      if (event.detail?.successful) return;
      pendingKey = null;
      rollbackEnable(form, event.detail?.xhr);
    },
    { signal },
  );

  window.addEventListener("pagehide", () => events.abort(), { once: true });
}

connectLineupEnable(document.getElementById("lineup-reorder"));
