// The toast's dismiss delay, hover/focus pause and fade live in CSS
// (`#notification` in app.css). This module only restarts that animation and
// pauses it while the tab is hidden, which CSS cannot observe.

function restart(notification) {
  notification.hidden = true;
  void notification.offsetWidth;
  notification.hidden = false;
}

function notificationElement(event) {
  const notification = event.target;
  if (!(notification instanceof HTMLElement) || notification.id !== "notification") return null;
  return notification;
}

export function showNotification(message) {
  const notification = document.getElementById("notification");
  if (!(notification instanceof HTMLElement)) return null;
  notification.textContent = message;
  restart(notification);
  return notification;
}

const documentEvents = new AbortController();

document.addEventListener(
  "htmx:oobAfterSwap",
  (event) => {
    const notification = notificationElement(event);
    if (!notification || notification.innerHTML.trim().length === 0) return;
    restart(notification);
  },
  { signal: documentEvents.signal },
);

document.addEventListener(
  "visibilitychange",
  () => {
    const notification = document.getElementById("notification");
    notification?.classList.toggle("is-paused", document.visibilityState === "hidden");
  },
  { signal: documentEvents.signal },
);

window.addEventListener("pagehide", () => documentEvents.abort(), { once: true });
