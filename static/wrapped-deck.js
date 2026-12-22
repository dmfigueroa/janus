import { createPageController } from "@janus/page-events";

const { signal } = createPageController();
const nearestIndex = (track, slides) => {
  const center = track.scrollLeft + track.clientWidth / 2;
  let [best, bestDist] = [0, Infinity];
  slides.forEach((s, i) => {
    const d = Math.abs(s.offsetLeft + s.offsetWidth / 2 - center);
    if (d < bestDist) [best, bestDist] = [i, d];
  });
  return best;
};

function syncNav(prev, next, idx, total) {
  const [atStart, atEnd] = [idx <= 0, idx >= total - 1];
  const [moveNext, movePrev] = [atStart && document.activeElement === prev, atEnd && document.activeElement === next];
  if (prev) prev.disabled = atStart;
  if (next) next.disabled = atEnd;
  if (moveNext) next?.focus();
  if (movePrev) prev?.focus();
}

function slideKeyTarget(key, active, total) {
  if (key === "ArrowRight") return active + 1;
  if (key === "ArrowLeft") return active - 1;
  if (key === "Home") return 0;
  if (key === "End") return total - 1;
  return null;
}

function bindDeck(deck) {
  const [track, status] = [deck.querySelector("[data-deck-track]"), deck.querySelector("[data-deck-status]")];
  const [prev, next] = [
    deck.querySelector('[data-direction="previous"]'),
    deck.querySelector('[data-direction="next"]'),
  ];
  const [slides, markers] = [[...(track?.children ?? [])], [...deck.querySelectorAll("[data-slide-index]")]];
  if (!track || slides.length === 0) return;

  let [active, settled, rafId, timer] = [0, 0, 0, 0];
  const setMarker = (idx) => {
    if (idx === active) return;
    active = idx;
    markers.forEach((m, i) => (i === idx ? m.setAttribute("aria-current", "true") : m.removeAttribute("aria-current")));
  };
  const settle = (idx, announce) => {
    setMarker(idx);
    syncNav(prev, next, idx, slides.length);
    if (announce && idx !== settled && status) {
      const name = slides[idx]?.dataset.markerName ?? "";
      status.textContent = `Slide ${idx + 1} of ${slides.length}${name ? `: ${name}` : ""}`;
    }
    settled = idx;
  };
  const goTo = (idx) => {
    const target = Math.max(0, Math.min(slides.length - 1, idx));
    const s = slides[target];
    track.scrollTo({ left: s.offsetLeft + s.offsetWidth / 2 - track.clientWidth / 2, behavior: "instant" });
    settle(target, true);
  };

  prev?.addEventListener("click", () => goTo(active - 1), { signal });
  next?.addEventListener("click", () => goTo(active + 1), { signal });
  for (const m of markers) m.addEventListener("click", () => goTo(Number(m.dataset.slideIndex)), { signal });
  track.addEventListener(
    "keydown",
    (event) => {
      const target = slideKeyTarget(event.key, active, slides.length);
      if (target === null) return;
      event.preventDefault();
      goTo(target);
    },
    { signal },
  );

  const [hasSnap, hasEnd] = ["onscrollsnapchange" in HTMLElement.prototype, "onscrollend" in window];
  track.addEventListener(
    "scroll",
    () => {
      if (!rafId) rafId = requestAnimationFrame(() => ((rafId = 0), setMarker(nearestIndex(track, slides))));
      if (!hasSnap && !hasEnd) {
        clearTimeout(timer);
        timer = window.setTimeout(() => settle(nearestIndex(track, slides), true), 140);
      }
    },
    { signal, passive: true },
  );
  if (hasSnap) {
    track.addEventListener(
      "scrollsnapchange",
      ({ snapTargetInline }) => settle(Math.max(0, slides.indexOf(snapTargetInline)), true),
      { signal },
    );
  } else if (hasEnd) {
    track.addEventListener("scrollend", () => settle(nearestIndex(track, slides), true), { signal });
  }
  signal.addEventListener("abort", () => (cancelAnimationFrame(rafId), clearTimeout(timer)), { once: true });
  settle(nearestIndex(track, slides), false);
}

function bindWallPrefetch() {
  if (typeof IntersectionObserver !== "function") return;
  let observed = null;
  const observer = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (!entry.isIntersecting) continue;
        observer.unobserve(entry.target);
        entry.target.dispatchEvent(new CustomEvent("wrapped-prefetch"));
      }
    },
    { rootMargin: "800px 0px" },
  );
  const attach = () => {
    const sentinel = document.getElementById("wrapped-wall-more");
    if (sentinel === observed) return;
    if (observed) observer.unobserve(observed);
    observed = sentinel;
    if (sentinel) observer.observe(sentinel);
  };
  document.addEventListener("htmx:afterSettle", attach, { signal });
  signal.addEventListener("abort", () => observer.disconnect(), { once: true });
  attach();
}

for (const deck of document.querySelectorAll("[data-wrapped-deck]")) bindDeck(deck);
bindWallPrefetch();
