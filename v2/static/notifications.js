let notificationDismissTimer = 0;

function clearNotificationTimer() {
  window.clearTimeout(notificationDismissTimer);
  notificationDismissTimer = 0;
}

function prefersReducedMotion() {
  return window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ?? false;
}

export function hideRequestError() {
  const banner = document.getElementById("request-error");
  if (banner) banner.hidden = true;
}

export function hideNotification() {
  clearNotificationTimer();
  const notification = document.getElementById("notification");
  if (notification) notification.hidden = true;
}

export function showRequestError(message) {
  const banner = document.getElementById("request-error");
  if (!banner) return;
  hideNotification();
  banner.textContent = message;
  banner.hidden = false;
}

export function showNotification(message, { durationMilliseconds = 4000, animate = false } = {}) {
  const notification = document.getElementById("notification");
  if (!notification) return;
  hideRequestError();
  clearNotificationTimer();
  notification.textContent = message;
  notification.hidden = false;
  if (durationMilliseconds > 0) {
    notificationDismissTimer = window.setTimeout(() => {
      notification.hidden = true;
      notificationDismissTimer = 0;
    }, durationMilliseconds);
  }
  if (animate && !prefersReducedMotion() && typeof notification.animate === "function") {
    notification.animate(
      [
        { opacity: 0, transform: "translateY(100%)" },
        { opacity: 1, transform: "translateY(0)" },
      ],
      {
        duration: 200,
        easing: "cubic-bezier(0.23, 1, 0.32, 1)",
        fill: "both",
      },
    );
  }
}

export function scheduleNotificationDismiss(notification) {
  clearNotificationTimer();
  if (!(notification instanceof HTMLElement) || notification.hidden) return;
  hideRequestError();
  const duration = Number(notification.dataset.dismissMs) || 5000;
  notificationDismissTimer = window.setTimeout(() => {
    notification.hidden = true;
    notificationDismissTimer = 0;
  }, duration);
}
