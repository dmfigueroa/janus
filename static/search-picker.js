import { createPageController } from "@janus/page-events";

let pointerOption = null;

function syncTargetLabel(input) {
  const picker = input.closest("details.search-watchlist-picker");
  const name = input.closest("label.search-watchlist-option")?.querySelector("span")?.textContent?.trim();
  const targetName = picker?.querySelector("[data-search-target-name]");
  if (name && targetName) {
    targetName.textContent = name;
    picker.dataset.targetSynced = "true";
  }
  return picker;
}

const { signal } = createPageController();

document.addEventListener(
  "pointerdown",
  ({ target }) => {
    pointerOption = target instanceof Element ? target.closest("label.search-watchlist-option") : null;
  },
  { signal },
);

document.addEventListener(
  "change",
  ({ target }) => {
    if (!(target instanceof HTMLInputElement) || target.type !== "radio" || target.name !== "watchlistId") return;
    const picker = syncTargetLabel(target);
    const wasPointer = pointerOption && pointerOption === target.closest("label.search-watchlist-option");
    pointerOption = null;
    if (picker && wasPointer) picker.open = false;
  },
  { signal },
);

document.addEventListener(
  "click",
  ({ detail, target }) => {
    if (!detail || !(target instanceof Element)) return;
    const input = target
      .closest("label.search-watchlist-option")
      ?.querySelector('input[type="radio"][name="watchlistId"]');
    if (!(input instanceof HTMLInputElement) || !input.checked) return;
    pointerOption = null;
    const picker = syncTargetLabel(input);
    if (picker) picker.open = false;
  },
  { signal },
);
