import { createPageController } from "@janus/page-events";

let pointerOption = null;

function syncTargetLabel(input) {
  const picker = input.closest("details.search-watchlist-picker");
  if (!picker) return null;
  const label = input.closest("label.search-watchlist-option");
  const name = label?.querySelector("span")?.textContent?.trim();
  const targetName = picker.querySelector("[data-search-target-name]");
  if (name && targetName) {
    targetName.textContent = name;
    picker.dataset.targetSynced = "true";
  }
  return picker;
}

function handlePointerDown(event) {
  const target = event.target instanceof Element ? event.target : null;
  pointerOption = target?.closest("label.search-watchlist-option") ?? null;
}

function handleChange(event) {
  const target = event.target;
  if (!(target instanceof HTMLInputElement)) return;
  if (target.type !== "radio" || target.name !== "watchlistId") return;
  const picker = syncTargetLabel(target);
  const option = target.closest("label.search-watchlist-option");
  const wasPointer = pointerOption !== null && pointerOption === option;
  pointerOption = null;
  if (picker && wasPointer) picker.open = false;
}

function handleClick(event) {
  if (event.detail === 0) return;
  const target = event.target instanceof Element ? event.target : null;
  const option = target?.closest("label.search-watchlist-option");
  if (!option) return;
  const input = option.querySelector('input[type="radio"][name="watchlistId"]');
  if (!(input instanceof HTMLInputElement) || !input.checked) return;
  pointerOption = null;
  const picker = syncTargetLabel(input);
  if (picker) picker.open = false;
}

const { signal } = createPageController();
document.addEventListener("pointerdown", handlePointerDown, { signal });
document.addEventListener("change", handleChange, { signal });
document.addEventListener("click", handleClick, { signal });
