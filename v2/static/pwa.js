let registration = null;
let waitingWorker = null;
let reloadRequested = false;

function updatePrompt() {
  return document.getElementById("pwa-update");
}

function showUpdatePrompt(worker) {
  const prompt = updatePrompt();
  if (!prompt) return;
  waitingWorker = worker;
  prompt.hidden = false;
}

function reloadAfterUpdate() {
  if (!reloadRequested) return;
  window.location.reload();
}

function requestUpdate() {
  const worker = waitingWorker ?? registration?.waiting;
  if (!worker) return;
  reloadRequested = true;
  worker.postMessage("SKIP_WAITING");
}

function handleUpdateFound() {
  const worker = registration?.installing;
  if (!worker) return;
  worker.addEventListener("statechange", () => {
    if (worker.state === "installed" && navigator.serviceWorker.controller) {
      showUpdatePrompt(worker);
    }
  });
}

function handleRegistration(registered) {
  registration = registered;
  if (registered.waiting && navigator.serviceWorker.controller) {
    showUpdatePrompt(registered.waiting);
  }
  registered.addEventListener("updatefound", handleUpdateFound);
  navigator.serviceWorker.addEventListener("controllerchange", reloadAfterUpdate);
  registered.update().catch((error) => {
    console.error("PWA startup update check failed:", error);
  });
}

function registerServiceWorker() {
  navigator.serviceWorker
    .register("/v2/sw.js", { scope: "/v2/", updateViaCache: "none" })
    .then(handleRegistration)
    .catch((error) => {
      console.error("PWA worker registration failed:", error);
    });
}

document.addEventListener("click", (event) => {
  const target = event.target;
  if (!(target instanceof Element)) return;
  if (!target.closest("[data-pwa-update]")) return;
  requestUpdate();
});

if ("serviceWorker" in navigator) {
  if (document.readyState === "complete") {
    registerServiceWorker();
  } else {
    window.addEventListener("load", registerServiceWorker, { once: true });
  }
}
