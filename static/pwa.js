import { createPageController } from "@janus/page-events";

const UPDATE_PHASE = { idle: "idle", waiting: "waiting", applying: "applying" };
const { signal } = createPageController();
let registration = null;
let waitingWorker = null;
let updatePhase = UPDATE_PHASE.idle;

function showUpdatePrompt(worker) {
  const prompt = document.getElementById("pwa-update");
  if (!prompt) return;
  waitingWorker = worker;
  updatePhase = UPDATE_PHASE.waiting;
  prompt.hidden = false;
}

function handleUpdateFound() {
  const worker = registration?.installing;
  if (!worker) return;
  worker.addEventListener(
    "statechange",
    () =>
      worker.state === "installed" &&
      navigator.serviceWorker.controller &&
      showUpdatePrompt(worker),
    { signal },
  );
}

function registerServiceWorker() {
  navigator.serviceWorker
    .register("/sw.js", { scope: "/", updateViaCache: "none" })
    .then((registered) => {
      registration = registered;
      if (registered.waiting && navigator.serviceWorker.controller) {
        showUpdatePrompt(registered.waiting);
      }
      registered.addEventListener("updatefound", handleUpdateFound, { signal });
      navigator.serviceWorker.addEventListener(
        "controllerchange",
        () => updatePhase === UPDATE_PHASE.applying && window.location.reload(),
        { signal },
      );
      registered
        .update()
        .catch((error) => console.error("PWA startup update check failed:", error));
    })
    .catch((error) => console.error("PWA worker registration failed:", error));
}

document.addEventListener(
  "click",
  ({ target }) => {
    if (!(target instanceof Element) || !target.closest("[data-pwa-update]")) return;
    const worker = waitingWorker ?? registration?.waiting;
    if (!worker) return;
    updatePhase = UPDATE_PHASE.applying;
    worker.postMessage("SKIP_WAITING");
  },
  { signal },
);

if ("serviceWorker" in navigator) {
  if (document.readyState === "complete") registerServiceWorker();
  else window.addEventListener("load", registerServiceWorker, { once: true, signal });
}
