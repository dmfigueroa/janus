import { createPageController } from "@janus/page-events";

const DRAG_DEADZONE = 8;
const DISMISS_VELOCITY = 0.11;
const DISMISS_DISTANCE_RATIO = 0.25;
const MAX_DISMISS_DISTANCE = 120;
const IGNORED_TARGET = 'input, textarea, select, [role="radiogroup"], button';
const HANDLE_SELECTOR = "[data-sheet-swipe-handle]";

function isMobileSheet() {
  return !window.matchMedia("(min-width: 48rem)").matches;
}

function dampedOffset(deltaY) {
  return deltaY >= 0 ? deltaY : -Math.pow(-deltaY, 0.65);
}

function shouldDismiss(dialog, deltaY, elapsedMs) {
  if (deltaY <= 0) return false;
  const threshold = Math.min(MAX_DISMISS_DISTANCE, dialog.clientHeight * DISMISS_DISTANCE_RATIO);
  return deltaY >= threshold || deltaY / Math.max(1, elapsedMs) > DISMISS_VELOCITY;
}

function syncSwipeSurface(dialog) {
  if (!isMobileSheet()) {
    dialog.removeAttribute("data-swipe-surface");
    return;
  }
  if (dialog.scrollTop > 0) {
    dialog.dataset.swipeSurface = "scrolled";
    return;
  }
  dialog.dataset.swipeSurface = dialog.scrollHeight > dialog.clientHeight ? "top" : "full";
}

function isSwipeHandle(target) {
  return target instanceof Element && Boolean(target.closest(HANDLE_SELECTOR));
}

function canStartSwipe(dialog, event) {
  if (!dialog.open || !isMobileSheet()) return false;
  if (event.pointerType === "mouse" || dialog.querySelector(".htmx-request")) return false;
  if (!isSwipeHandle(event.target) && dialog.scrollTop > 0) return false;
  return !(event.target instanceof Element && event.target.closest(IGNORED_TARGET));
}

function closeDialog(dialog) {
  // Force layout before clearing transform so the closing transition starts at the dragged offset.
  void dialog.offsetHeight;
  dialog.style.transform = "";
  if (typeof dialog.requestClose === "function") dialog.requestClose();
  else dialog.close();
}

const SWIPE_PHASE = { idle: "idle", tracking: "tracking", dragging: "dragging" };

function createDragState(dialog) {
  return {
    dialog,
    pointerId: null,
    startX: 0,
    startY: 0,
    startTime: 0,
    phase: SWIPE_PHASE.idle,
  };
}

function resetDrag(state) {
  if (state.pointerId !== null && state.dialog.hasPointerCapture?.(state.pointerId)) {
    state.dialog.releasePointerCapture(state.pointerId);
  }
  state.pointerId = null;
  state.phase = SWIPE_PHASE.idle;
  state.dialog.classList.remove("is-dragging");
}

function beginDragIfPulledDown(state, deltaX, deltaY) {
  if (Math.abs(deltaY) < DRAG_DEADZONE && Math.abs(deltaX) < DRAG_DEADZONE) return false;
  if (deltaY < DRAG_DEADZONE || Math.abs(deltaX) >= Math.abs(deltaY)) {
    resetDrag(state);
    return false;
  }
  state.phase = SWIPE_PHASE.dragging;
  state.dialog.classList.add("is-dragging");
  state.dialog.setPointerCapture?.(state.pointerId);
  return true;
}

function handlePointerMove(state, event) {
  if (event.pointerId !== state.pointerId) return;
  const deltaY = event.clientY - state.startY;
  if (
    state.phase !== SWIPE_PHASE.dragging &&
    !beginDragIfPulledDown(state, event.clientX - state.startX, deltaY)
  ) {
    return;
  }
  state.dialog.style.transform = `translate3d(0, ${dampedOffset(deltaY)}px, 0)`;
}

function finishSwipe(state, deltaY, cancelled) {
  const wasDragging = state.phase === SWIPE_PHASE.dragging;
  const elapsed = Date.now() - state.startTime;
  resetDrag(state);
  if (!wasDragging) return;
  if (!cancelled && shouldDismiss(state.dialog, deltaY, elapsed)) {
    closeDialog(state.dialog);
    return;
  }
  state.dialog.style.transform = "";
}

function observeDialogOpen(dialog, signal) {
  if (typeof MutationObserver !== "function") return;
  const observer = new MutationObserver(() => syncSwipeSurface(dialog));
  observer.observe(dialog, { attributes: true, attributeFilter: ["open"] });
  signal.addEventListener("abort", () => observer.disconnect(), { once: true });
}

function bindSheetSwipe(dialog) {
  if (dialog.dataset.sheetSwipeBound === "true") {
    syncSwipeSurface(dialog);
    return;
  }
  dialog.dataset.sheetSwipeBound = "true";

  const state = createDragState(dialog);
  const { signal } = createPageController();

  observeDialogOpen(dialog, signal);
  syncSwipeSurface(dialog);

  dialog.addEventListener(
    "pointerdown",
    (event) => {
      if (state.pointerId !== null || !canStartSwipe(dialog, event)) return;
      state.pointerId = event.pointerId;
      state.startX = event.clientX;
      state.startY = event.clientY;
      state.startTime = Date.now();
      state.phase = SWIPE_PHASE.tracking;
    },
    { signal },
  );
  dialog.addEventListener("pointermove", (event) => handlePointerMove(state, event), { signal });
  dialog.addEventListener(
    "pointerup",
    (event) => {
      if (event.pointerId === state.pointerId) {
        finishSwipe(state, event.clientY - state.startY, false);
      }
    },
    { signal },
  );
  dialog.addEventListener(
    "pointercancel",
    (event) => {
      if (event.pointerId === state.pointerId) finishSwipe(state, 0, true);
    },
    { signal },
  );
  dialog.addEventListener("scroll", () => syncSwipeSurface(dialog), { passive: true, signal });
  dialog.addEventListener(
    "close",
    () => {
      resetDrag(state);
      dialog.style.transform = "";
      syncSwipeSurface(dialog);
    },
    { signal },
  );
  window.addEventListener("resize", () => syncSwipeSurface(dialog), { passive: true, signal });
}

function attachIfPresent() {
  const dialog = document.getElementById("search-dialog");
  if (!(dialog instanceof HTMLDialogElement)) return;
  bindSheetSwipe(dialog);
  window.requestAnimationFrame?.(() => syncSwipeSurface(dialog));
}

attachIfPresent();

const swapEvents = createPageController();
document.addEventListener("htmx:afterSwap", attachIfPresent, { signal: swapEvents.signal });
