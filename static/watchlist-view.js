import { createPageController } from "@janus/page-events";

function openReel({ detail, target }) {
  if (target.id !== "queue-focus") return;
  if (detail.requestConfig?.elt?.matches(".queue-pick")) {
    target.querySelector("dialog")?.showModal();
  }
}

const { signal } = createPageController();
document.addEventListener("htmx:afterSwap", openReel, { signal });
