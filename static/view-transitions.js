import { createPageController } from "@janus/page-events";
import {
  classifyNavigation,
  consumeOutgoing,
  createTagSession,
  parseRoute,
  saveOutgoing,
  tagCrossDoc,
  tagPickerThumbs,
  tagStageThumbs,
} from "@janus/view-transition-targets";

const prefersReducedMotion = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;

let lastClickedLink = null;
let outgoingSession = null;
let incomingSession = null;
let htmxSession = null;
let htmxKind = null;
let htmxLineupKey = null;

function cleanupTransition(transition, session, onDone) {
  const ready = transition.ready.catch((error) => {
    if (error?.name !== "InvalidStateError") throw error;
  });
  void ready
    .then(() => transition.finished)
    .catch(() => undefined)
    .finally(() => {
      session.clear();
      onDone();
    });
}

function runCrossDoc(transition, fromRoute, toRoute, { isOutgoing, toUrl = "", outgoing = null }) {
  if (!transition || prefersReducedMotion()) return;
  const previous = isOutgoing ? outgoingSession : incomingSession;
  previous?.clear();
  const session = createTagSession();
  if (isOutgoing) outgoingSession = session;
  else incomingSession = session;
  const type = classifyNavigation(fromRoute, toRoute);
  if (type) transition.types.add(type);
  tagCrossDoc(session, fromRoute, toRoute, { isOutgoing, clickedLink: isOutgoing ? lastClickedLink : null, outgoing });
  if (isOutgoing) saveOutgoing(session, toUrl);
  cleanupTransition(transition, session, () => {
    if (isOutgoing && outgoingSession === session) outgoingSession = null;
    if (!isOutgoing && incomingSession === session) incomingSession = null;
  });
}

function clearHtmxState() {
  htmxSession?.clear();
  htmxSession = null;
  htmxKind = null;
  htmxLineupKey = null;
}

function onPageShow({ persisted }) {
  if (!persisted) return;
  outgoingSession?.clear();
  incomingSession?.clear();
  outgoingSession = null;
  incomingSession = null;
  lastClickedLink = null;
  clearHtmxState();
}

function onHtmxBeforeTransition(event) {
  const element = event.detail?.elt || event.target;
  if (!(element instanceof Element)) return;
  if (prefersReducedMotion()) return void event.preventDefault();
  if (element.matches("[data-watch-now-pick]")) {
    htmxKind = "stage";
    htmxLineupKey = element.dataset.watchNowPick;
  } else if (element.matches("[data-watch-now-back]")) {
    htmxKind = "picker";
    htmxLineupKey = document.querySelector("[data-watch-now-stage]")?.dataset.watchNowStage || null;
  } else {
    return;
  }
  htmxSession?.clear();
  const session = createTagSession();
  htmxSession = session;
  if (htmxKind === "stage") tagPickerThumbs(session, htmxLineupKey);
  else tagStageThumbs(session);
}

function onHtmxAfterSwap() {
  if (!htmxKind) return;
  const kind = htmxKind;
  const key = htmxLineupKey;
  clearHtmxState();
  const active = document.activeViewTransition;
  if (prefersReducedMotion() || !active) return;
  const session = createTagSession();
  htmxSession = session;
  if (kind === "stage") tagStageThumbs(session);
  else tagPickerThumbs(session, key);
  cleanupTransition(active, session, () => {
    if (htmxSession === session) htmxSession = null;
  });
}

const { signal } = createPageController();
document.addEventListener(
  "click",
  ({ target }) => (lastClickedLink = target instanceof Element ? target.closest("a[href]") : null),
  { capture: true, signal },
);
window.addEventListener(
  "pageswap",
  ({ activation, viewTransition }) => {
    if (activation?.entry?.url)
      runCrossDoc(viewTransition, parseRoute(location.href), parseRoute(activation.entry.url), {
        isOutgoing: true,
        toUrl: activation.entry.url,
      });
  },
  { signal },
);
window.addEventListener(
  "pagereveal",
  ({ viewTransition }) => {
    const activationFromUrl = window.navigation?.activation?.from?.url || "";
    const outgoing = consumeOutgoing(activationFromUrl);
    runCrossDoc(viewTransition, parseRoute(activationFromUrl || outgoing?.from || ""), parseRoute(location.href), {
      isOutgoing: false,
      outgoing,
    });
  },
  { signal },
);
window.addEventListener("pageshow", onPageShow, { signal });
document.addEventListener("htmx:beforeTransition", onHtmxBeforeTransition, { signal });
document.addEventListener("htmx:afterSwap", onHtmxAfterSwap, { signal });
document.addEventListener("htmx:swapError", clearHtmxState, { signal });
