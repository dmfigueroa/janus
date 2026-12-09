import { requestElement } from "@janus/request-element";

function openerFrom(event, openSelector) {
  return requestElement(event)?.closest(openSelector) ?? null;
}

function isDialogSwapTarget(target, dialog, formId, containedSwap) {
  if (!(target instanceof Element)) return false;
  if (target.id === formId) return true;
  return containedSwap && dialog.contains(target);
}

function clearOpening(state, token, force) {
  const unmatched = state.activeOpenRequest && state.activeOpenRequest !== token;
  if (!force && unmatched) return;
  state.opening = false;
  state.activeOpenRequest = null;
}

function rejectStaleSwap(event, state, openSelector) {
  const opener = openerFrom(event, openSelector);
  if (!opener) return;
  const token = event.detail?.xhr || opener;
  const current = state.opening && (!state.activeOpenRequest || state.activeOpenRequest === token);
  if (current) return;
  if (event.detail) event.detail.shouldSwap = false;
  event.preventDefault();
}

function revealDialog(dialog, state, openOnSwap) {
  const shouldOpen = !dialog.open && (state.opening || openOnSwap);
  if (!shouldOpen) return;
  state.opening = false;
  state.activeOpenRequest = null;
  dialog.showModal();
}

function onOpenerClick(event, { state, openSelector, focusFromOpener, onOpen }) {
  const opener = event.target instanceof Element ? event.target.closest(openSelector) : null;
  if (!opener) return;
  const focusTarget = focusFromOpener(opener);
  state.returnFocus = focusTarget instanceof Element ? focusTarget : null;
  state.opening = true;
  state.activeOpenRequest = null;
  onOpen?.(opener);
}

function onAfterSwap(
  event,
  { dialog, state, formId, containedSwap, openOnSwap, refocusWhileOpen },
) {
  if (!isDialogSwapTarget(event.detail?.target, dialog, formId, containedSwap)) return;
  revealDialog(dialog, state, openOnSwap);
  if (refocusWhileOpen && dialog.open) dialog.querySelector("[autofocus]")?.focus();
}

function onDialogClose(state) {
  const target = state.skipReturnFocus ? null : state.returnFocus;
  state.returnFocus = null;
  state.skipReturnFocus = false;
  if (!target?.isConnected) return;
  // Native dialog close focus fixup runs after this event and would override
  // a synchronous restore, so hand focus back on the next microtask.
  queueMicrotask(() => {
    if (target.isConnected) target.focus();
  });
}

function bindStaleGuard(lazyDialog, signal) {
  if (!lazyDialog.guardStaleSwap) return;
  document.addEventListener(
    "htmx:beforeRequest",
    (event) => {
      const opener = openerFrom(event, lazyDialog.openSelector);
      if (!opener) return;
      lazyDialog.state.activeOpenRequest = event.detail?.xhr || opener;
    },
    { signal },
  );
  document.addEventListener(
    "htmx:beforeSwap",
    (event) => rejectStaleSwap(event, lazyDialog.state, lazyDialog.openSelector),
    { signal },
  );
}

function bindOpenerFailure(lazyDialog, signal) {
  if (lazyDialog.openerErrorMode === "none") return;
  const onFailure = (event) => {
    const opener = openerFrom(event, lazyDialog.openSelector);
    if (!opener) return;
    clearOpening(
      lazyDialog.state,
      event.detail?.xhr || opener,
      lazyDialog.openerErrorMode === "any",
    );
  };
  document.addEventListener("htmx:responseError", onFailure, { signal });
  document.addEventListener("htmx:sendError", onFailure, { signal });
}

function bindAbort(lazyDialog, signal) {
  if (!lazyDialog.clearOnAbort) return;
  document.addEventListener(
    "htmx:abort",
    (event) => {
      const opener = openerFrom(event, lazyDialog.openSelector);
      if (!opener) return;
      clearOpening(lazyDialog.state, event.detail?.xhr || opener, false);
    },
    { signal },
  );
}

function bindRefresh(lazyDialog, signal) {
  if (!lazyDialog.isRefreshTarget || !lazyDialog.onRefresh) return;
  document.addEventListener(
    "htmx:afterSettle",
    (event) => {
      if (!lazyDialog.isRefreshTarget(event.detail?.target)) return;
      lazyDialog.onRefresh();
    },
    { signal },
  );
}

function openerAsFocus(opener) {
  return opener;
}

function closeAfterSave(dialog, state) {
  if (!dialog.open) return;
  state.skipReturnFocus = true;
  dialog.close();
}

function createLazyDialog(dialog, options, state) {
  const guardStaleSwap = options.guardStaleSwap === true;
  return {
    dialog,
    state,
    formId: options.formId,
    openSelector: options.openSelector,
    guardStaleSwap,
    clearOnAbort: options.clearOnAbort === true,
    openerErrorMode: options.openerError ?? (guardStaleSwap ? "matching" : "none"),
    openOnSwap: options.openOnSwap === true,
    containedSwap: options.containedSwap !== false,
    refocusWhileOpen: options.refocusWhileOpen !== false,
    focusFromOpener: options.focusFromOpener ?? openerAsFocus,
    onOpen: options.onOpen,
    isRefreshTarget: options.isRefreshTarget,
    onRefresh: options.onRefresh,
    closeAfterSave: () => closeAfterSave(dialog, state),
  };
}

export function connectLazyDialog(options) {
  const dialog = options.dialog;
  if (!(dialog instanceof HTMLDialogElement)) return null;
  const events = new AbortController();
  const { signal } = events;
  const state = {
    returnFocus: null,
    opening: false,
    activeOpenRequest: null,
    skipReturnFocus: false,
  };
  const lazyDialog = createLazyDialog(dialog, options, state);

  document.addEventListener("click", (event) => onOpenerClick(event, lazyDialog), { signal });
  document.addEventListener("htmx:afterSwap", (event) => onAfterSwap(event, lazyDialog), {
    signal,
  });
  bindStaleGuard(lazyDialog, signal);
  bindOpenerFailure(lazyDialog, signal);
  bindAbort(lazyDialog, signal);
  bindRefresh(lazyDialog, signal);
  dialog.addEventListener(
    "cancel",
    (event) => {
      if (dialog.querySelector(".htmx-request")) event.preventDefault();
    },
    { signal },
  );
  dialog.addEventListener("close", () => onDialogClose(state), { signal });
  options.validate?.(dialog, signal);
  window.addEventListener("pagehide", () => events.abort(), { once: true });
  return { signal, closeAfterSave: lazyDialog.closeAfterSave };
}
