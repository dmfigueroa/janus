export function createPageController() {
  const controller = new AbortController();
  const { signal } = controller;
  window.addEventListener(
    "pagehide",
    (event) => {
      if (event.persisted) return;
      controller.abort();
    },
    { signal },
  );
  return controller;
}
