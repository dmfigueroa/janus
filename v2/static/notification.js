const DEFAULT_DISMISS_MS = 5000;

let dismissTimer = 0;

function dismissDelay(notification) {
  const declared = Number(notification.dataset.dismissMs);
  return Number.isFinite(declared) && declared > 0 ? declared : DEFAULT_DISMISS_MS;
}

function armDismiss(notification) {
  window.clearTimeout(dismissTimer);
  if (notification.hidden) return;
  dismissTimer = window.setTimeout(() => {
    notification.hidden = true;
  }, dismissDelay(notification));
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

document.addEventListener("htmx:oobAfterSwap", (event) => {
  const notification = event.target;
  if (!(notification instanceof HTMLElement) || notification.id !== "notification") return;
  armDismiss(notification);
});

window.addEventListener("pagehide", () => window.clearTimeout(dismissTimer), { once: true });
