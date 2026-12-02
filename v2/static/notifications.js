let notificationDismissTimer = 0;

function clearNotificationTimer() {
  window.clearTimeout(notificationDismissTimer);
  notificationDismissTimer = 0;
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

export function showNotification(message, { durationMilliseconds = 4000 } = {}) {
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
