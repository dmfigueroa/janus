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
        animation: watchlist.dragDuration(),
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
          if (watchlist.blocked() || watchlist.unchanged(event)) return;
          watchlist.saveDrop(event.item);
        },
      });
    });
  }

  static destroy(watchlist) {
    this.containers(watchlist).forEach((container) => Sortable.get(container)?.destroy());
  }

  static runItemIds(group) {
    const articleIds = [...group.querySelectorAll("article")].map((item) => item.dataset.itemId);
    if (articleIds.length > 0) return articleIds;
    return (group.dataset.watchedRunIds || "").split(",").filter(Boolean);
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
}
