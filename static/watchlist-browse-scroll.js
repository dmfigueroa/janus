import { createPageController } from "@janus/page-events";

const { signal } = createPageController();
let saved = null;

function capture({ detail }) {
  if (detail?.shouldSwap === false || detail?.target?.id !== "watchlist-browse") return;
  saved =
    detail.elt?.id === "watchlist-search"
      ? null
      : {
          scrollY: window.scrollY,
          open: [...detail.target.querySelectorAll("details.watchlist-section[open]")].map(
            ({ id }) => id,
          ),
        };
}

function restore() {
  if (!saved) return;
  const { scrollY, open } = saved;
  saved = null;
  for (const id of open) {
    const section = document.getElementById(id);
    if (section instanceof HTMLDetailsElement) section.open = true;
  }
  window.scrollTo(0, scrollY);
}

document.addEventListener("htmx:beforeSwap", capture, { signal });
document.addEventListener("htmx:afterSwap", () => saved && window.scrollTo(0, saved.scrollY), {
  signal,
});
document.addEventListener("htmx:afterSettle", restore, { signal });
