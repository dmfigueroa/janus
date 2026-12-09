function requestedWatched(button) {
  const raw = button.getAttribute("hx-vals");
  if (!raw) return null;
  try {
    const value = JSON.parse(raw).isWatched;
    return typeof value === "boolean" ? value : null;
  } catch {
    return null;
  }
}

function applyWatched(row, watched) {
  row.classList.toggle("is-watched", watched);
  const status = row.querySelector(".item-status");
  if (status) {
    status.classList.toggle("is-watched", watched);
    status.setAttribute("aria-pressed", String(watched));
    const title = row.querySelector("h3")?.textContent ?? "";
    status.setAttribute(
      "aria-label",
      watched ? `Mark ${title} unwatched` : `Mark ${title} watched`,
    );
  }
  row.querySelectorAll(".item-quiet-watch").forEach((button) => {
    button.hidden = watched;
  });
}

function watchedControl(target) {
  return target instanceof Element ? target.closest(".item-status, .item-quiet-watch") : null;
}

function timelineRoot(from) {
  return from instanceof Element ? from.closest(".timeline") : null;
}

function setWatchedBusy(timeline, busy, except) {
  if (!timeline) return;
  if (busy) {
    timeline.setAttribute("aria-busy", "true");
    timeline.dataset.watchedPending = "1";
  } else {
    timeline.removeAttribute("aria-busy");
    delete timeline.dataset.watchedPending;
  }
  timeline.querySelectorAll(".item-status, .item-quiet-watch").forEach((control) => {
    if (except && control === except) return;
    control.disabled = busy;
  });
}

const events = new AbortController();

document.addEventListener(
  "click",
  (event) => {
    const button = watchedControl(event.target);
    if (!button) return;
    const timeline = timelineRoot(button);
    if (!timeline) return;
    if (timeline.getAttribute("aria-busy") === "true") {
      event.preventDefault();
      event.stopImmediatePropagation();
      return;
    }
    setWatchedBusy(timeline, true, button);
  },
  { capture: true, signal: events.signal },
);

document.addEventListener(
  "htmx:beforeRequest",
  (event) => {
    const button = watchedControl(event.detail?.elt);
    if (!button) return;
    const watched = requestedWatched(button);
    const row = button.closest("article[data-item-id]");
    if (watched === null || !row) return;
    applyWatched(row, watched);
    setWatchedBusy(timelineRoot(button), true);
  },
  { signal: events.signal },
);

document.addEventListener(
  "htmx:afterRequest",
  (event) => {
    const timeline = document.querySelector(".timeline");
    if (!timeline?.dataset.watchedPending) return;
    const button = watchedControl(event.detail?.elt);
    if (button && !event.detail?.successful) {
      document
        .getElementById("reorder-recovery")
        ?.dispatchEvent(new CustomEvent("reconcile", { bubbles: true }));
    }
    setWatchedBusy(timeline, false);
  },
  { signal: events.signal },
);

window.addEventListener("pagehide", () => events.abort(), { once: true });
