import { createPageController } from "@janus/page-events";

const { signal } = createPageController();
let registration = null;
let waitingWorker = null;
const UPDATE_PHASE = { idle: "idle", waiting: "waiting", applying: "applying" };
let updatePhase = UPDATE_PHASE.idle;

function updatePrompt() {
  return document.getElementById("pwa-update");
}

function showUpdatePrompt(worker) {
  const prompt = updatePrompt();
  if (!prompt) return;
  waitingWorker = worker;
  updatePhase = UPDATE_PHASE.waiting;
  prompt.hidden = false;
}

function reloadAfterUpdate() {
  if (updatePhase !== UPDATE_PHASE.applying) return;
  window.location.reload();
}

function requestUpdate() {
  const worker = waitingWorker ?? registration?.waiting;
  if (!worker) return;
  updatePhase = UPDATE_PHASE.applying;
  worker.postMessage("SKIP_WAITING");
}

function handleUpdateFound() {
  const worker = registration?.installing;
  if (!worker) return;
  worker.addEventListener(
    "statechange",
    () => {
      if (worker.state === "installed" && navigator.serviceWorker.controller) {
        showUpdatePrompt(worker);
      }
    },
    { signal },
  );
}

function handleRegistration(registered) {
  registration = registered;
  if (registered.waiting && navigator.serviceWorker.controller) {
    showUpdatePrompt(registered.waiting);
  }
  registered.addEventListener("updatefound", handleUpdateFound, { signal });
  navigator.serviceWorker.addEventListener("controllerchange", reloadAfterUpdate, { signal });
  registered.update().catch((error) => {
    console.error("PWA startup update check failed:", error);
  });
}

function registerServiceWorker() {
  navigator.serviceWorker
    .register("/sw.js", { scope: "/", updateViaCache: "none" })
    .then(handleRegistration)
    .catch((error) => {
      console.error("PWA worker registration failed:", error);
    });
}

document.addEventListener(
  "click",
  (event) => {
    const target = event.target;
    if (!(target instanceof Element)) return;
    if (!target.closest("[data-pwa-update]")) return;
    requestUpdate();
  },
  { signal },
);

if ("serviceWorker" in navigator) {
  if (document.readyState === "complete") {
    registerServiceWorker();
  } else {
    window.addEventListener("load", registerServiceWorker, { once: true, signal });
  }
}
