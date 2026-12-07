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

function applyProgressRatio(progress, watched, total) {
  const fill = progress.querySelector(".progress-fill");
  const track = progress.querySelector(".progress-track");
  if (!fill) return;
  const percent = total > 0 ? Math.round((watched / total) * 100) : 0;
  fill.style.setProperty("--progress", (percent / 100).toFixed(2));
  fill.classList.toggle("complete", total > 0 && watched >= total);
  track?.setAttribute("aria-valuenow", String(percent));
}

function restoreProgress() {
  const progress = document.getElementById("watchlist-progress");
  if (!progress) return;
  const watched = Number(progress.dataset.watched);
  const total = Number(progress.dataset.total);
  if (!Number.isFinite(watched) || !Number.isFinite(total)) return;
  applyProgressRatio(progress, watched, total);
}

function previewProgress(wasWatched, willWatch) {
  if (wasWatched === willWatch) return;
  const progress = document.getElementById("watchlist-progress");
  if (!progress) return;
  const watched = Number(progress.dataset.watched);
  const total = Number(progress.dataset.total);
  if (!Number.isFinite(watched) || !Number.isFinite(total) || total <= 0) return;
  const delta = willWatch ? 1 : -1;
  const next = Math.min(total, Math.max(0, watched + delta));
  applyProgressRatio(progress, next, total);
}

function syncProgressLabels(target, incoming) {
  const labels = target.querySelector(".watchlist-progress-labels");
  const nextLabels = incoming.querySelector(".watchlist-progress-labels");
  if (labels && nextLabels) labels.replaceChildren(...nextLabels.childNodes);
  const track = target.querySelector(".progress-track");
  const nextTrack = incoming.querySelector(".progress-track");
  if (track && nextTrack) {
    track.setAttribute("aria-valuenow", nextTrack.getAttribute("aria-valuenow") ?? "0");
  }
}

function syncProgressInPlace(target, incoming) {
  const fill = target.querySelector(".progress-fill");
  const nextFill = incoming.querySelector(".progress-fill");
  if (!fill || !nextFill) return false;
  target.dataset.watched = incoming.dataset.watched ?? "";
  target.dataset.total = incoming.dataset.total ?? "";
  syncProgressLabels(target, incoming);
  const ratio = nextFill.style.getPropertyValue("--progress").trim();
  if (ratio) fill.style.setProperty("--progress", ratio);
  fill.classList.toggle("complete", nextFill.classList.contains("complete"));
  return true;
}

function applyWatched(row, watched) {
  const wasWatched = row.classList.contains("is-watched");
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
  previewProgress(wasWatched, watched);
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

function incomingProgress(fragment) {
  if (!fragment) return null;
  if (fragment instanceof HTMLElement && fragment.id === "watchlist-progress") return fragment;
  return fragment.querySelector?.("#watchlist-progress") ?? null;
}

function handleProgressOob(event) {
  const target = event.detail?.target;
  if (!(target instanceof HTMLElement) || target.id !== "watchlist-progress") return;
  const incoming = incomingProgress(event.detail?.fragment);
  if (incoming && syncProgressInPlace(target, incoming)) event.preventDefault();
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

document.addEventListener("htmx:oobBeforeSwap", handleProgressOob, { signal: events.signal });

document.addEventListener(
  "htmx:afterRequest",
  (event) => {
    const timeline = document.querySelector(".timeline");
    if (!timeline?.dataset.watchedPending) return;
    const button = watchedControl(event.detail?.elt);
    if (button && !event.detail?.successful) {
      restoreProgress();
      document
        .getElementById("reorder-recovery")
        ?.dispatchEvent(new CustomEvent("reconcile", { bubbles: true }));
    }
    setWatchedBusy(timeline, false);
  },
  { signal: events.signal },
);

window.addEventListener("pagehide", () => events.abort(), { once: true });
