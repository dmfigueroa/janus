function eventElement(event) {
  const element = event.detail?.elt || event.detail?.requestConfig?.elt;
  return element instanceof Element ? element : null;
}

function openerFrom(event, openSelector) {
  return eventElement(event)?.closest(openSelector) ?? null;
}

function isSessionTarget(target, dialog, formId, containedSwap) {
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

function onSessionClick(event, { state, openSelector, focusFromOpener, onOpen }) {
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
  if (!isSessionTarget(event.detail?.target, dialog, formId, containedSwap)) return;
  revealDialog(dialog, state, openOnSwap);
  if (refocusWhileOpen && dialog.open) dialog.querySelector("[autofocus]")?.focus();
}

function onDialogClose(state) {
  if (!state.skipReturnFocus && state.returnFocus?.isConnected) state.returnFocus.focus();
  state.returnFocus = null;
  state.skipReturnFocus = false;
}

function bindStaleGuard(session, signal) {
  if (!session.guardStaleSwap) return;
  document.addEventListener(
    "htmx:beforeRequest",
    (event) => {
      const opener = openerFrom(event, session.openSelector);
      if (!opener) return;
      session.state.activeOpenRequest = event.detail?.xhr || opener;
    },
    { signal },
  );
  document.addEventListener(
    "htmx:beforeSwap",
    (event) => rejectStaleSwap(event, session.state, session.openSelector),
    { signal },
  );
}

function bindOpenerFailure(session, signal) {
  if (session.openerErrorMode === "none") return;
  const onFailure = (event) => {
    const opener = openerFrom(event, session.openSelector);
    if (!opener) return;
    clearOpening(session.state, event.detail?.xhr || opener, session.openerErrorMode === "any");
  };
  document.addEventListener("htmx:responseError", onFailure, { signal });
  document.addEventListener("htmx:sendError", onFailure, { signal });
}

function bindAbort(session, signal) {
  if (!session.clearOnAbort) return;
  document.addEventListener(
    "htmx:abort",
    (event) => {
      const opener = openerFrom(event, session.openSelector);
      if (!opener) return;
      clearOpening(session.state, event.detail?.xhr || opener, false);
    },
    { signal },
  );
}

function bindRefresh(session, signal) {
  if (!session.isRefreshTarget || !session.onRefresh) return;
  document.addEventListener(
    "htmx:afterSettle",
    (event) => {
      if (!session.isRefreshTarget(event.detail?.target)) return;
      session.onRefresh();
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

function createSession(dialog, options, state) {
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

export function connectDialogSession(options) {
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
  const session = createSession(dialog, options, state);

  document.addEventListener("click", (event) => onSessionClick(event, session), { signal });
  document.addEventListener("htmx:afterSwap", (event) => onAfterSwap(event, session), { signal });
  bindStaleGuard(session, signal);
  bindOpenerFailure(session, signal);
  bindAbort(session, signal);
  bindRefresh(session, signal);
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
  return { signal, closeAfterSave: session.closeAfterSave };
}
