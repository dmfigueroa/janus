const DEFAULT_DISMISS_MS = 5000;

let dismissTimer = 0;
let remainingMs = 0;
let startedAt = 0;
let activeNotification = null;
let hovered = false;
let focused = false;
let notificationEvents = null;

function dismissDelay(notification) {
  const source = notification.querySelector("[data-dismiss-ms]") ?? notification;
  const declared = Number(source.dataset.dismissMs);
  return Number.isFinite(declared) && declared > 0 ? declared : DEFAULT_DISMISS_MS;
}

function shouldPause() {
  return hovered || focused || document.visibilityState === "hidden";
}

function clearDismissTimer() {
  window.clearTimeout(dismissTimer);
  dismissTimer = 0;
}

function pauseDismiss() {
  if (!dismissTimer) return;
  clearDismissTimer();
  remainingMs = Math.max(0, remainingMs - (Date.now() - startedAt));
}

function resumeDismiss() {
  if (!activeNotification || activeNotification.hidden || dismissTimer || shouldPause()) return;
  if (remainingMs <= 0) {
    activeNotification.hidden = true;
    return;
  }
  startedAt = Date.now();
  dismissTimer = window.setTimeout(() => {
    dismissTimer = 0;
    remainingMs = 0;
    if (activeNotification) activeNotification.hidden = true;
  }, remainingMs);
}

function bindNotification(notification) {
  if (activeNotification === notification && notificationEvents) return;
  notificationEvents?.abort();
  notificationEvents = new AbortController();
  const { signal } = notificationEvents;
  hovered = false;
  focused = false;
  notification.addEventListener(
    "pointerenter",
    () => {
      hovered = true;
      pauseDismiss();
    },
    { signal },
  );
  notification.addEventListener(
    "pointerleave",
    () => {
      hovered = false;
      resumeDismiss();
    },
    { signal },
  );
  notification.addEventListener(
    "focusin",
    () => {
      focused = true;
      pauseDismiss();
    },
    { signal },
  );
  notification.addEventListener(
    "focusout",
    (event) => {
      if (event.relatedTarget instanceof Node && notification.contains(event.relatedTarget)) return;
      focused = false;
      resumeDismiss();
    },
    { signal },
  );
}

function armDismiss(notification) {
  clearDismissTimer();
  bindNotification(notification);
  activeNotification = notification;
  if (notification.hidden) return;
  remainingMs = dismissDelay(notification);
  resumeDismiss();
}

export function showNotification(message) {
  const notification = document.getElementById("notification");
  if (!(notification instanceof HTMLElement)) return null;
  notification.textContent = message;
  notification.dataset.dismissMs = String(DEFAULT_DISMISS_MS);
  notification.hidden = false;
  armDismiss(notification);
  return notification;
}

const documentEvents = new AbortController();

document.addEventListener(
  "htmx:oobAfterSwap",
  (event) => {
    const notification = event.target;
    if (!(notification instanceof HTMLElement) || notification.id !== "notification") return;
    if (notification.innerHTML.trim().length > 0) notification.hidden = false;
    armDismiss(notification);
  },
  { signal: documentEvents.signal },
);

document.addEventListener(
  "visibilitychange",
  () => {
    if (document.visibilityState === "hidden") pauseDismiss();
    else resumeDismiss();
  },
  { signal: documentEvents.signal },
);

window.addEventListener(
  "pagehide",
  () => {
    clearDismissTimer();
    notificationEvents?.abort();
    documentEvents.abort();
  },
  { once: true },
);
