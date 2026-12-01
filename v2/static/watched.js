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

document.addEventListener("htmx:beforeRequest", (event) => {
  const button = watchedControl(event.detail?.elt);
  if (!button) return;
  const watched = requestedWatched(button);
  const row = button.closest("article[data-item-id]");
  if (watched === null || !row) return;
  applyWatched(row, watched);
});

document.addEventListener("htmx:afterRequest", (event) => {
  const button = watchedControl(event.detail?.elt);
  if (!button || event.detail?.successful) return;
  document
    .getElementById("reorder-recovery")
    ?.dispatchEvent(new CustomEvent("reconcile", { bubbles: true }));
});
