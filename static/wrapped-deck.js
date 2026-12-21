import { createPageController } from "@janus/page-events";

const { signal } = createPageController();

const reduceMotion = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;

function nearestSlideIndex(track, slides) {
  const center = track.scrollLeft + track.clientWidth / 2;
  let bestIndex = 0;
  let bestDistance = Number.POSITIVE_INFINITY;
  for (let index = 0; index < slides.length; index += 1) {
    const slide = slides[index];
    const slideCenter = slide.offsetLeft + slide.offsetWidth / 2;
    const distance = Math.abs(slideCenter - center);
    if (distance < bestDistance) {
      bestDistance = distance;
      bestIndex = index;
    }
  }
  return bestIndex;
}

function scrollToSlide(track, slide) {
  const targetLeft = slide.offsetLeft + slide.offsetWidth / 2 - track.clientWidth / 2;
  track.scrollTo({ left: targetLeft, behavior: reduceMotion() ? "auto" : "smooth" });
}

function updateMarkers(markers, activeIndex) {
  for (let index = 0; index < markers.length; index += 1) {
    if (index === activeIndex) {
      markers[index].setAttribute("aria-current", "true");
    } else {
      markers[index].removeAttribute("aria-current");
    }
  }
}

function updateNavButtons(previousButton, nextButton, activeIndex, total) {
  const atStart = activeIndex <= 0;
  const atEnd = activeIndex >= total - 1;
  const prevHadFocus = document.activeElement === previousButton;
  const nextHadFocus = document.activeElement === nextButton;
  if (previousButton) previousButton.disabled = atStart;
  if (nextButton) nextButton.disabled = atEnd;
  if (atStart && prevHadFocus) nextButton?.focus();
  if (atEnd && nextHadFocus) previousButton?.focus();
}

function bindDeck(deck) {
  const track = deck.querySelector("[data-deck-track]");
  const status = deck.querySelector("[data-deck-status]");
  const previousButton = deck.querySelector('[data-direction="previous"]');
  const nextButton = deck.querySelector('[data-direction="next"]');
  const slides = [...(track?.children ?? [])];
  const markers = [...deck.querySelectorAll("[data-slide-index]")];
  if (!track || slides.length === 0) return;

  let activeIndex = 0;
  let settledIndex = 0;
  let pendingIndex = null;
  let rafId = 0;
  let settleTimer = 0;

  function applyActive(index) {
    if (index === activeIndex) return;
    activeIndex = index;
    updateMarkers(markers, index);
  }

  function settle(index, announce) {
    pendingIndex = null;
    applyActive(index);
    updateNavButtons(previousButton, nextButton, index, slides.length);
    if (announce && index !== settledIndex && status) {
      const name = slides[index]?.dataset.markerName ?? "";
      status.textContent = `Slide ${index + 1} of ${slides.length}${name ? `: ${name}` : ""}`;
    }
    settledIndex = index;
  }

  function goTo(index) {
    const clamped = Math.max(0, Math.min(slides.length - 1, index));
    pendingIndex = clamped;
    applyActive(clamped);
    scrollToSlide(track, slides[clamped]);
  }

  previousButton?.addEventListener("click", () => goTo((pendingIndex ?? activeIndex) - 1), { signal });
  nextButton?.addEventListener("click", () => goTo((pendingIndex ?? activeIndex) + 1), { signal });

  for (const marker of markers) {
    marker.addEventListener("click", () => goTo(Number.parseInt(marker.dataset.slideIndex ?? "0", 10)), { signal });
  }

  const hasSnapChange = "onscrollsnapchange" in HTMLElement.prototype;
  const hasScrollEnd = "onscrollend" in window;

  track.addEventListener(
    "scroll",
    () => {
      if (pendingIndex === null && !rafId) {
        rafId = requestAnimationFrame(() => {
          rafId = 0;
          applyActive(nearestSlideIndex(track, slides));
        });
      }
      if (!hasSnapChange && !hasScrollEnd) {
        clearTimeout(settleTimer);
        settleTimer = window.setTimeout(() => settle(nearestSlideIndex(track, slides), true), 140);
      }
    },
    { signal, passive: true },
  );

  if (hasSnapChange) {
    track.addEventListener(
      "scrollsnapchange",
      ({ snapTargetInline }) => {
        const index = slides.indexOf(snapTargetInline);
        settle(index >= 0 ? index : nearestSlideIndex(track, slides), true);
      },
      { signal },
    );
  } else if (hasScrollEnd) {
    track.addEventListener("scrollend", () => settle(nearestSlideIndex(track, slides), true), { signal });
  }

  signal.addEventListener(
    "abort",
    () => {
      cancelAnimationFrame(rafId);
      clearTimeout(settleTimer);
    },
    { once: true },
  );

  settle(nearestSlideIndex(track, slides), false);
}

for (const deck of document.querySelectorAll("[data-wrapped-deck]")) {
  bindDeck(deck);
}
