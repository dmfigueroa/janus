const { test } = require("node:test");
const assert = require("node:assert/strict");
const { openReorderPage, page } = require("./reorder-browser-fixtures.cjs");

test("active drags block fragment swaps and swaps do not duplicate initialization", async () => {
  const markup = page([1, 2]).replace(
    "</article>",
    '<button type="button" data-item-actions-trigger="1" popovertarget="item-actions-menu-1">...</button><div id="item-actions-menu-1" class="item-actions-menu" popover="auto"></div></article>',
  );
  const session = await openReorderPage(markup);
  try {
    assert.deepEqual(
      await session.page.evaluate(() => {
        const timelineElement = document.querySelector("watchlist-reorder");
        const sortable = window.Sortable.get(timelineElement);
        const actionTrigger = timelineElement.querySelector('[data-item-actions-trigger="1"]');
        const actionMenu = timelineElement.querySelector(".item-actions-menu");
        let popoverHidden = false;
        actionMenu.hidePopover = () => {
          popoverHidden = true;
        };
        timelineElement.setDragging(true);
        const dragging = {
          triggerDisabled: actionTrigger.disabled,
          popoverHidden,
          handlesEnabled: [...timelineElement.querySelectorAll(".reorder-handle")].every(
            (handle) => handle.disabled === false,
          ),
          busy: timelineElement.hasAttribute("aria-busy"),
          status: document.getElementById("reorder-status").textContent,
        };
        const duringDrag = new CustomEvent("htmx:beforeSwap", {
          detail: { target: timelineElement },
          cancelable: true,
        });
        document.dispatchEvent(duringDrag);
        timelineElement.setDragging(false);
        const afterTriggerDisabled = actionTrigger.disabled;
        const afterDrag = new CustomEvent("htmx:beforeSwap", {
          detail: { target: timelineElement },
          cancelable: true,
        });
        document.dispatchEvent(afterDrag);
        document.dispatchEvent(new Event("htmx:load"));
        return {
          dragging,
          duringPrevented: duringDrag.defaultPrevented,
          afterTriggerDisabled,
          afterPrevented: afterDrag.defaultPrevented,
          sameSortable: window.Sortable.get(timelineElement) === sortable,
        };
      }),
      {
        dragging: {
          triggerDisabled: true,
          popoverHidden: true,
          handlesEnabled: true,
          busy: false,
          status: "",
        },
        duringPrevented: true,
        afterTriggerDisabled: false,
        afterPrevented: false,
        sameSortable: true,
      },
    );
  } finally {
    await session.close();
  }
});

test("collapsed watched groups reject incoming drops while expanded groups accept them", async () => {
  const session = await openReorderPage(
    '<watchlist-reorder class="timeline"><p id="reorder-status"></p><article data-item-id="1"></article><details><summary>Watched</summary><article data-item-id="2"></article></details><article data-item-id="3"></article></watchlist-reorder>',
  );
  try {
    assert.deepEqual(
      await session.page.evaluate(() => {
        const timelineElement = document.querySelector("watchlist-reorder");
        const group = document.querySelector("details");
        const source = window.Sortable.get(timelineElement);
        const destination = window.Sortable.get(group);
        const moved = timelineElement.querySelector('[data-item-id="3"]');
        const acceptsDrop = () =>
          destination.option("group").checkPut(destination, source, moved, {});
        const collapsed = acceptsDrop();
        group.open = true;
        return {
          collapsed,
          expanded: acceptsDrop(),
          order: [...timelineElement.querySelectorAll("article")].map((row) => row.dataset.itemId),
        };
      }),
      { collapsed: false, expanded: true, order: ["1", "2", "3"] },
    );
  } finally {
    await session.close();
  }
});
