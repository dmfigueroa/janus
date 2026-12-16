export class WatchlistReorderGroups {
  static containers(watchlist) {
    return [watchlist, ...watchlist.querySelectorAll(":scope > details")];
  }

  static initialize(watchlist) {
    this.containers(watchlist).forEach((container) => {
      if (Sortable.get(container)) return;
      Sortable.create(container, {
        group: {
          name: "watchlist-items",
          put: () => !container.matches("details:not([open])"),
        },
        draggable: "article",
        handle: ".reorder-handle",
        animation: window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ? 0 : 150,
        easing: "cubic-bezier(0.23, 1, 0.32, 1)",
        delay: 180,
        delayOnTouchOnly: true,
        touchStartThreshold: 5,
        onMove: () => !watchlist.blocked(),
        onStart: () => {
          watchlist.setDragging(true);
        },
        onEnd: (event) => {
          watchlist.setDragging(false);
          if (watchlist.blocked() || (event.from === event.to && event.oldIndex === event.newIndex))
            return;
          watchlist.saveDrop(event.item);
        },
      });
    });
  }

  static destroy(watchlist) {
    this.containers(watchlist).forEach((container) => Sortable.get(container)?.destroy());
  }

  static setDisabled(watchlist, disabled) {
    this.containers(watchlist).forEach((container) =>
      Sortable.get(container)?.option("disabled", disabled),
    );
  }

  static runItemIds(group) {
    const articleIds = [...group.querySelectorAll("article")].map((item) => item.dataset.itemId);
    if (articleIds.length > 0) return articleIds;
    return (group.dataset.watchedRunIds || "").split(",").filter(Boolean);
  }

  static expandedIds(watchlist) {
    return [...watchlist.querySelectorAll(":scope > details[open]")].flatMap((group) =>
      this.runItemIds(group),
    );
  }

  static visibleRows(watchlist) {
    return [...watchlist.querySelectorAll("article[data-item-id]")].filter(
      (row) => row.getClientRects().length,
    );
  }

  static dropAnchor(watchlist, row) {
    const order = this.visibleRows(watchlist);
    const index = order.indexOf(row);
    const reference = order[index - 1] ?? order[index + 1];
    return reference ? { reference, position: index > 0 ? "after" : "before" } : null;
  }

  static keyboardAnchor(watchlist, row, key) {
    const order = this.visibleRows(watchlist);
    const direction = {
      ArrowUp: { offset: -1, position: "before" },
      ArrowDown: { offset: 1, position: "after" },
    }[key];
    const reference = order[order.indexOf(row) + direction.offset];
    return reference ? { reference, position: direction.position } : null;
  }

  static focusAfterLazyLoad(watchlist, group, activeId, signal) {
    group.addEventListener(
      "htmx:afterSettle",
      () => {
        watchlist
          .querySelector(`[data-item-id="${activeId}"] button`)
          ?.focus({ preventScroll: true });
      },
      { once: true, signal },
    );
  }

  static restoreGroup(watchlist, group, expanded, activeId, signal) {
    const ids = this.runItemIds(group);
    if (!ids.some((id) => expanded.includes(id) || id === activeId)) return;
    if (group.querySelector(".watched-run-loading")) {
      window.htmx?.process?.(group);
      if (ids.includes(activeId)) this.focusAfterLazyLoad(watchlist, group, activeId, signal);
    }
    group.open = true;
  }

  static restoreExpanded(watchlist, expanded, activeId, signal) {
    watchlist
      .querySelectorAll(":scope > details")
      .forEach((group) => this.restoreGroup(watchlist, group, expanded, activeId, signal));
  }

  static dispatchRequest(watchlist, source, trigger, values, signal) {
    if (values) source.setAttribute("hx-vals", JSON.stringify(values));
    watchlist.pendingSource = source;
    return new Promise((resolve, reject) => {
      source.addEventListener(
        "htmx:afterRequest",
        (event) => {
          if (values) source.removeAttribute("hx-vals");
          watchlist.pendingSource = null;
          watchlist.pendingXhr = null;
          if (event.detail.successful) resolve();
          else reject(new Error("Request failed."));
        },
        { once: true, signal },
      );
      source.dispatchEvent(new CustomEvent(trigger, { bubbles: true }));
    });
  }
}
