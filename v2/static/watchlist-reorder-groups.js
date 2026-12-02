function reorderContainers(root) {
  return [root, ...root.querySelectorAll("details")];
}

export function reorderEventSource(event) {
  return event.detail?.elt ?? event.detail?.requestConfig?.elt ?? event.target;
}

export function visibleReorderRows(root) {
  return [...root.querySelectorAll("article[data-item-id]")].filter(
    (row) => !row.closest("details:not([open])"),
  );
}

export function expandedWatchedIds(root) {
  return [...root.querySelectorAll("details[open]")].flatMap((group) =>
    [...group.querySelectorAll("article")].map((item) => item.dataset.itemId),
  );
}

export function restoreExpandedWatchedGroups(root, expanded, activeId) {
  root.querySelectorAll("details").forEach((group) => {
    group.open = [...group.querySelectorAll("article")].some(
      (item) => expanded.includes(item.dataset.itemId) || item.dataset.itemId === activeId,
    );
  });
}

export function setReorderControlsState(root, selector, disabled) {
  root.querySelectorAll(selector).forEach((control) => {
    control.disabled = disabled;
  });
}

export function hideReorderMenus(root) {
  root.querySelectorAll(".item-actions-menu").forEach((menu) => menu.hidePopover?.());
}

export function focusReorderRow(root, activeId) {
  root.querySelector(`[data-item-id="${CSS.escape(activeId)}"] button`)?.focus({
    preventScroll: true,
  });
}

export function initializeReorderGroups(root, handlers) {
  reorderContainers(root).forEach((container) => {
    if (Sortable.get(container)) return;
    Sortable.create(container, {
      group: {
        name: "watchlist-items",
        put: () => !container.matches("details:not([open])"),
      },
      draggable: "article",
      handle: ".reorder-handle",
      animation: handlers.animation,
      delay: 180,
      delayOnTouchOnly: true,
      touchStartThreshold: 5,
      onMove: () => handlers.canMove(),
      onStart: () => handlers.onStart(),
      onEnd: (event) => handlers.onEnd(event),
    });
  });
}

export function setReorderGroupsDisabled(root, disabled) {
  reorderContainers(root).forEach((container) => {
    Sortable.get(container)?.option("disabled", disabled);
  });
}

export function destroyReorderGroups(root) {
  reorderContainers(root).forEach((container) => Sortable.get(container)?.destroy());
}

export function sendReorderRequest({ source, trigger, values, controller, getPendingXhr, onDone }) {
  const { signal } = controller;
  if (values) source.setAttribute("hx-vals", JSON.stringify(values));
  const matches = (event) => {
    if (reorderEventSource(event) !== source) return false;
    const pendingXhr = getPendingXhr();
    return !pendingXhr || event.detail?.xhr === pendingXhr;
  };
  return new Promise((resolve, reject) => {
    let settled = false;
    const settle = (error) => {
      if (settled) return;
      settled = true;
      if (values) source.removeAttribute("hx-vals");
      onDone();
      controller.abort();
      if (error) reject(error);
      else resolve();
    };
    const suppressError = (event) => {
      if (matches(event)) event.preventDefault();
    };
    const onAfter = (event) => {
      if (matches(event)) settle(event.detail?.successful ? null : new Error("Request failed."));
    };
    const onAbort = (event) => {
      if (matches(event)) settle(new Error("Request aborted."));
    };
    source.addEventListener("htmx:responseError", suppressError, { signal });
    source.addEventListener("htmx:sendError", suppressError, { signal });
    source.addEventListener("htmx:afterRequest", onAfter, { signal });
    source.addEventListener("htmx:abort", onAbort, { signal });
    source.addEventListener("htmx:sendAbort", onAbort, { signal });
    signal.addEventListener("abort", () => settle(new Error("Request cancelled.")), { once: true });
    source.dispatchEvent(new CustomEvent(trigger, { bubbles: true }));
  });
}
