import { createPageController } from "@janus/page-events";

function openReel({ detail, target }) {
  if (target.id !== "queue-focus") return;
  if (detail.requestConfig?.elt?.matches(".queue-pick")) {
    target.querySelector("dialog")?.showModal();
  }
}

function collapseWatchedRun({ target }) {
  if (!(target instanceof Element)) return;
  const trigger = target.closest("[data-watched-run-collapse]");
  if (!trigger) return;
  const run = trigger.closest("details.watched-run");
  if (!(run instanceof HTMLDetailsElement)) return;
  run.open = false;
  const summary = run.querySelector(":scope > summary");
  if (summary instanceof HTMLElement) summary.focus();
}

const { signal } = createPageController();
document.addEventListener("htmx:afterSwap", openReel, { signal });
document.addEventListener("click", collapseWatchedRun, { signal });
