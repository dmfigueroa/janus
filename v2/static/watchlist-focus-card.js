import { buildFocusMorphSpecs, captureFocusSnapshot } from "@janus/watchlist-focus-morph";

const SCRUB_DURATION = 1000;

function supportsScrollTimeline() {
  return (
    typeof window.ScrollTimeline === "function" &&
    typeof CSS !== "undefined" &&
    CSS.supports("(animation-timeline: scroll()) and (animation-range: 0% 100%)")
  );
}

function queryCardElements(card) {
  return {
    poster: card.querySelector(".poster-slot"),
    label: card.querySelector(".queue-focus-label"),
    title: card.querySelector("h3"),
    parent: card.querySelector(".item-parent"),
    action: card.querySelector(".queue-watch"),
    secondary: Array.from(card.querySelectorAll(".poster-label, .item-authors, .item-meta")),
  };
}

class WatchlistFocusCard extends HTMLElement {
  #events;
  #animations = [];
  #metrics = null;
  #timeline = null;
  #usingNativeTimeline = false;

  connectedCallback() {
    this.#events = new AbortController();
    const queue = this.closest(".watchlist-queue");
    const toolbar = this.closest(".watchlist")?.querySelector(".watchlist-toolbar");
    const card = this.querySelector(".queue-focus");
    if (!queue || !toolbar || !card) return;

    const { signal } = this.#events;
    const mobile = window.matchMedia("(width < 48rem)");
    const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)");

    const rebuild = () => {
      this.#clearAnimations();
      this.removeAttribute("data-collapsed");
      this.#metrics = null;
      if (!mobile.matches) {
        this.#clearLayoutVars(queue);
        return;
      }
      this.#metrics = this.#measure(queue, toolbar, card, reducedMotion.matches);
      this.#sync(queue, reducedMotion.matches);
    };

    const handleScroll = () => {
      if (!mobile.matches || !this.#metrics) return;
      this.#sync(queue, reducedMotion.matches);
    };

    rebuild();
    window.addEventListener("scroll", handleScroll, { passive: true, signal });
    window.addEventListener("resize", rebuild, { signal });
    reducedMotion.addEventListener("change", rebuild, { signal });
  }

  #clearLayoutVars(queue) {
    queue.style.removeProperty("--focus-toolbar-height");
    queue.style.removeProperty("--focus-slot-size");
    queue.style.removeProperty("--focus-collapse-delta");
    this.style.removeProperty("--focus-slot-size");
    this.style.removeProperty("--focus-collapsed-size");
  }

  #measure(queue, toolbar, card, isReducedMotion) {
    const toolbarHeight = toolbar.getBoundingClientRect().height;
    queue.style.setProperty("--focus-toolbar-height", `${toolbarHeight}px`);
    this.style.removeProperty("--focus-slot-size");

    const elements = queryCardElements(card);
    const expanded = captureFocusSnapshot(card, elements);
    const expandedSlotHeight = this.getBoundingClientRect().height;
    const queueTopDocument = queue.getBoundingClientRect().top + window.scrollY;

    this.setAttribute("data-collapsed", "");
    const collapsed = captureFocusSnapshot(card, elements);
    this.removeAttribute("data-collapsed");

    const startY = Math.max(0, queueTopDocument - toolbarHeight);
    const distance = Math.max(1, expanded.cardHeight - collapsed.cardHeight);
    this.style.setProperty("--focus-collapsed-size", `${collapsed.cardHeight}px`);

    if (isReducedMotion) {
      queue.style.removeProperty("--focus-slot-size");
      return { startY, endY: startY + distance, distance, specs: [] };
    }

    const existingSlot = queue.style.getPropertyValue("--focus-slot-size");
    const slotHeight =
      window.scrollY > startY && existingSlot ? existingSlot : `${expandedSlotHeight}px`;
    queue.style.setProperty("--focus-slot-size", slotHeight);
    this.style.setProperty("--focus-slot-size", slotHeight);
    queue.style.removeProperty("--focus-collapse-delta");
    const specs = buildFocusMorphSpecs(this, card, elements, expanded, collapsed);
    return { startY, endY: startY + distance, distance, specs };
  }

  #startScrub() {
    if (this.#animations.length > 0 || !this.#metrics) return;
    const { startY, endY, specs } = this.#metrics;
    this.#usingNativeTimeline = supportsScrollTimeline();
    if (this.#usingNativeTimeline) {
      this.#timeline ??= new window.ScrollTimeline({
        source: document.documentElement,
        axis: "block",
      });
      this.#animations = specs.map(({ target, keyframes, pseudoElement }) =>
        target.animate(keyframes, {
          timeline: this.#timeline,
          rangeStart: `${startY}px`,
          rangeEnd: `${endY}px`,
          fill: "both",
          pseudoElement,
        }),
      );
      return;
    }
    this.#animations = specs.map(({ target, keyframes, pseudoElement }) => {
      const animation = target.animate(keyframes, {
        duration: SCRUB_DURATION,
        fill: "both",
        pseudoElement,
      });
      animation.pause();
      return animation;
    });
  }

  #clearAnimations() {
    for (const animation of this.#animations) animation.cancel();
    this.#animations = [];
  }

  #sync(queue, isReducedMotion) {
    const { startY, endY, distance } = this.#metrics;
    const collapsePoint = isReducedMotion ? startY : endY;
    if (window.scrollY >= collapsePoint) {
      this.#clearAnimations();
      this.setAttribute("data-collapsed", "");
      if (isReducedMotion && !queue.style.getPropertyValue("--focus-collapse-delta")) {
        queue.style.setProperty("--focus-collapse-delta", `${distance}px`);
      }
      return;
    }

    this.removeAttribute("data-collapsed");
    if (isReducedMotion) {
      queue.style.removeProperty("--focus-collapse-delta");
      return;
    }

    this.#startScrub();
    if (!this.#usingNativeTimeline) {
      const progress = Math.min(1, Math.max(0, (window.scrollY - startY) / distance));
      for (const animation of this.#animations) animation.currentTime = progress * SCRUB_DURATION;
    }
  }

  disconnectedCallback() {
    this.#clearAnimations();
    this.#events?.abort();
  }
}

customElements.define("watchlist-focus-card", WatchlistFocusCard);
