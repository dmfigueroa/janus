const prototypeEvents = new AbortController();
const { signal } = prototypeEvents;

function isEditableTarget(target) {
  if (!(target instanceof Element)) return false;
  return Boolean(target.closest("input, textarea, select, [contenteditable]"));
}

function updateLineupParam(key) {
  const nextUrl = new URL(window.location.href);
  if (key) nextUrl.searchParams.set("lineup", key);
  else nextUrl.searchParams.delete("lineup");
  window.history.replaceState(null, "", nextUrl);
}

function selectTab(root, key, shouldFocus) {
  const tabs = Array.from(root.querySelectorAll("[data-lineup-key]"));
  const panels = Array.from(root.querySelectorAll("[data-proto-a-panel]"));
  for (const tab of tabs) {
    const active = tab.dataset.lineupKey === key;
    tab.setAttribute("aria-selected", String(active));
    tab.setAttribute("tabindex", active ? "0" : "-1");
    tab.toggleAttribute("focusgroupstart", active);
    if (active) {
      tab.scrollIntoView({ block: "nearest", inline: "nearest", container: "nearest" });
      if (shouldFocus) tab.focus();
    }
  }
  for (const panel of panels) {
    const active = panel.dataset.protoAPanel === key;
    panel.hidden = active ? false : "until-found";
  }
  updateLineupParam(key);
}

function activeSlideIndex(track) {
  const slides = Array.from(track.querySelectorAll("[data-proto-slide]"));
  if (slides.length === 0) return 0;
  const trackLeft = track.getBoundingClientRect().left;
  let nearest = 0;
  let bestDistance = Number.POSITIVE_INFINITY;
  for (let index = 0; index < slides.length; index += 1) {
    const distance = Math.abs(slides[index].getBoundingClientRect().left - trackLeft);
    if (distance < bestDistance) {
      bestDistance = distance;
      nearest = index;
    }
  }
  return nearest;
}

function syncCarouselIndicators(carousel, index, announce) {
  const dots = Array.from(carousel.querySelectorAll("[data-proto-dot]"));
  for (const dot of dots) {
    const isCurrent = Number(dot.dataset.protoDot) === index;
    dot.setAttribute("aria-current", String(isCurrent));
  }
  if (!announce) return;
  const status = carousel.querySelector("[data-proto-carousel-status]");
  if (status) status.textContent = `Option ${index + 1} of ${dots.length}`;
}

function scrollCarouselTo(carousel, targetIndex) {
  const track = carousel.querySelector("[data-proto-track]");
  const slides = Array.from(carousel.querySelectorAll("[data-proto-slide]"));
  if (!track || slides.length === 0) return;
  const wrapped = ((targetIndex % slides.length) + slides.length) % slides.length;
  const delta = slides[wrapped].getBoundingClientRect().left - track.getBoundingClientRect().left;
  track.scrollBy({ left: delta });
  syncCarouselIndicators(carousel, wrapped, true);
}

function selectSplitLineup(root, key) {
  const pickers = Array.from(root.querySelectorAll("[data-proto-b-pick]"));
  const stages = Array.from(root.querySelectorAll("[data-proto-b-stage]"));
  for (const picker of pickers) {
    picker.setAttribute("aria-pressed", String(picker.dataset.protoBPick === key));
  }
  for (const stage of stages) {
    stage.hidden = stage.dataset.protoBStage !== key;
  }
  root.dataset.mobileView = "stage";
  updateLineupParam(key);
}

function handleTabKeydown(event, tab) {
  const root = tab.closest("[data-proto-a]");
  if (!root) return;
  const tabs = Array.from(root.querySelectorAll("[data-lineup-key]"));
  const current = tabs.indexOf(tab);
  if (current < 0) return;
  const keyOffsets = {
    ArrowRight: 1,
    ArrowLeft: -1,
    Home: -current,
    End: tabs.length - 1 - current,
  };
  const offset = keyOffsets[event.key];
  if (offset === undefined) return;
  event.preventDefault();
  const next = tabs[(current + offset + tabs.length) % tabs.length];
  selectTab(root, next.dataset.lineupKey, true);
}

function hasModifierKey(event) {
  return event.altKey || event.ctrlKey || event.metaKey || event.shiftKey;
}

function navigateSwitcher(key) {
  const selector = key === "ArrowLeft" ? "[data-proto-prev]" : "[data-proto-next]";
  const link = document.querySelector(`[data-proto-switcher] ${selector}`);
  if (link instanceof HTMLAnchorElement) window.location.assign(link.href);
}

function handleSwitcherKeydown(event) {
  if (hasModifierKey(event) || isEditableTarget(event.target)) return;
  const tab = event.target instanceof Element ? event.target.closest("[data-lineup-key]") : null;
  if (tab) {
    handleTabKeydown(event, tab);
    return;
  }
  if (event.key === "ArrowLeft" || event.key === "ArrowRight") navigateSwitcher(event.key);
}

function handleCarouselClick(target) {
  const dirButton = target.closest("[data-proto-dir]");
  if (dirButton) {
    const carousel = dirButton.closest("[data-proto-carousel]");
    const track = carousel?.querySelector("[data-proto-track]");
    if (!carousel || !track) return true;
    const step = dirButton.dataset.protoDir === "next" ? 1 : -1;
    scrollCarouselTo(carousel, activeSlideIndex(track) + step);
    return true;
  }
  const dot = target.closest("[data-proto-dot]");
  if (!dot) return false;
  const carousel = dot.closest("[data-proto-carousel]");
  if (carousel) scrollCarouselTo(carousel, Number(dot.dataset.protoDot));
  return true;
}

function handleSplitIndexClick(target) {
  const pick = target.closest("[data-proto-b-pick]");
  if (pick) {
    const root = pick.closest("[data-proto-b]");
    if (root) selectSplitLineup(root, pick.dataset.protoBPick);
    return true;
  }
  const back = target.closest("[data-proto-b-back]");
  if (!back) return false;
  const root = back.closest("[data-proto-b]");
  if (root) {
    root.dataset.mobileView = "picker";
    updateLineupParam("");
  }
  return true;
}

function handleDocumentClick(event) {
  if (!(event.target instanceof Element)) return;
  const tab = event.target.closest("[data-lineup-key]");
  if (tab) {
    const root = tab.closest("[data-proto-a]");
    if (root) selectTab(root, tab.dataset.lineupKey, false);
    return;
  }
  if (handleCarouselClick(event.target)) return;
  handleSplitIndexClick(event.target);
}

function handleAccordionToggle(event) {
  const details = event.target;
  if (!(details instanceof HTMLDetailsElement) || !details.matches("[data-proto-c-lineup]")) return;
  if (!details.open) return;
  if (!Object.hasOwn(HTMLDetailsElement.prototype, "name")) {
    const name = CSS.escape(details.getAttribute("name") || "");
    for (const other of document.querySelectorAll(`details[name="${name}"]`)) {
      if (other !== details) other.open = false;
    }
  }
  updateLineupParam(details.dataset.protoCLineup);
}

function handleBeforeMatch(event) {
  const panel =
    event.target instanceof Element ? event.target.closest("[data-proto-a-panel]") : null;
  const root = panel?.closest("[data-proto-a]");
  if (root && panel) selectTab(root, panel.dataset.protoAPanel, false);
}

function handleCarouselScrollEnd(event) {
  const track = event.target instanceof Element ? event.target.closest("[data-proto-track]") : null;
  const carousel = track?.closest("[data-proto-carousel]");
  if (carousel && track) syncCarouselIndicators(carousel, activeSlideIndex(track), true);
}

document.addEventListener("keydown", handleSwitcherKeydown, { signal });
document.addEventListener("click", handleDocumentClick, { signal });
document.addEventListener("toggle", handleAccordionToggle, { capture: true, signal });
document.addEventListener("beforematch", handleBeforeMatch, { signal });
document.addEventListener("scrollend", handleCarouselScrollEnd, { capture: true, signal });
window.addEventListener("pagehide", () => prototypeEvents.abort(), { once: true });
