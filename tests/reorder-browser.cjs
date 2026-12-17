const { test } = require("node:test");
const assert = require("node:assert/strict");
const { JSDOM } = require("jsdom");
const fs = require("node:fs");
const path = require("node:path");
const {
  installReorderModules,
  openReorderPage,
  page,
  timeline,
  whenReorderSettled,
  whenStatus,
} = require("./reorder-browser-fixtures.cjs");
const { pageEvents, source: moduleSource } = require("./dialog-browser-modules.cjs");
const root = path.resolve(__dirname, "..");

test("keyboard reorder saves intent and restores authoritative order and focus after failure", async () => {
  const markup = page([1, 2]);
  const { dom, window, calls } = openReorderPage(markup, (_, options) =>
    options
      ? {
          ok: true,
          text: async () => markup.replace('role="status"></p>', 'role="status">Stale anchor</p>'),
        }
      : { ok: true, text: async () => markup },
  );
  const button = window.document.querySelector("button");
  const settled = whenReorderSettled(window, "Stale anchor");
  button.focus();
  button.dispatchEvent(
    new window.KeyboardEvent("keydown", { key: "ArrowDown", altKey: true, bubbles: true }),
  );
  assert.equal(window.document.querySelector("article").dataset.itemId, "2");
  assert.equal(window.document.getElementById("reorder-status").textContent, "Saving order…");
  const swap = new window.CustomEvent("htmx:beforeSwap", {
    detail: { target: window.document.querySelector("watchlist-reorder") },
    cancelable: true,
  });
  window.document.dispatchEvent(swap);
  assert.equal(swap.defaultPrevented, true, "fragment swaps wait for the save and reconcile");
  await settled;
  assert.deepEqual(JSON.parse(calls[0].options.body), {
    movedItemId: "1",
    referenceItemId: "2",
    position: "after",
  });
  assert.equal(calls.length, 1);
  assert.equal(window.document.querySelector("article").dataset.itemId, "1");
  assert.equal(window.document.activeElement.closest("article").dataset.itemId, "1");
  assert.match(window.document.getElementById("reorder-status").textContent, /Stale anchor/);
  dom.window.close();
});

test("drops submit the visible anchor and preserve filters, scroll and focus on success", async () => {
  const { dom, window, calls, scrolled } = openReorderPage(
    page([1, 2]),
    (_, options) =>
      options
        ? {
            ok: true,
            text: async () =>
              timeline([2, 1]).replace(
                "</watchlist-reorder>",
                '<p id="reorder-status">Order saved.</p></watchlist-reorder>',
              ),
          }
        : { ok: true, text: async () => timeline([2, 1]) },
    { scrollY: 420 },
  );
  const timelineElement = window.document.querySelector("watchlist-reorder");
  const first = timelineElement.querySelector('[data-item-id="1"]');
  const second = timelineElement.querySelector('[data-item-id="2"]');
  const settled = whenReorderSettled(window, "Order saved.");
  timelineElement.insertBefore(second, first);
  timelineElement.saveDrop(second);
  assert.deepEqual(
    [...timelineElement.querySelectorAll("article")].map((row) => row.dataset.itemId),
    ["2", "1"],
  );
  await settled;
  assert.deepEqual(JSON.parse(calls[0].options.body), {
    movedItemId: "2",
    referenceItemId: "1",
    position: "before",
  });
  assert.equal(calls.length, 1);
  assert.equal(new URL(calls[0].url, window.location.href).search, window.location.search);
  assert.equal(window.document.getElementById("query").value, "first");
  assert.equal(window.document.getElementById("reorder-status").textContent, "Order saved.");
  assert.deepEqual(scrolled, [420]);
  assert.equal(window.document.activeElement.closest("article").dataset.itemId, "2");
  dom.window.close();
});

test("failed reconciliation requests a refresh instead of implying a saved order", async () => {
  const { dom, window, calls } = openReorderPage(page([1, 2]), () => ({ ok: false }));
  const timelineElement = window.document.querySelector("watchlist-reorder");
  const button = window.document.querySelector("button");
  const failed = whenStatus(window, /Refresh before reordering again/);
  button.dispatchEvent(
    new window.KeyboardEvent("keydown", { key: "ArrowDown", altKey: true, bubbles: true }),
  );
  await failed;
  assert.match(
    window.document.getElementById("reorder-status").textContent,
    /Refresh before reordering again/,
  );
  assert.equal(timelineElement.getAttribute("aria-busy"), "true");
  const blockedClick = new window.MouseEvent("click", { bubbles: true, cancelable: true });
  button.dispatchEvent(blockedClick);
  assert.equal(blockedClick.defaultPrevented, true);
  const attemptsBefore = calls.length;
  button.dispatchEvent(
    new window.KeyboardEvent("keydown", { key: "ArrowUp", altKey: true, bubbles: true }),
  );
  assert.equal(calls.length, attemptsBefore);
  dom.window.close();
});

test("Sortable initializes lazily on first handle press, active drags block swaps and action triggers", () => {
  const markup = page([1, 2]).replace(
    "</article>",
    '<button type="button" data-item-actions-trigger="1" popovertarget="item-actions-menu-1">...</button><div id="item-actions-menu-1" class="item-actions-menu" popover="auto"></div></article>',
  );
  const { dom, window } = openReorderPage(markup, () => {
    throw new Error("No request expected");
  });
  const timelineElement = window.document.querySelector("watchlist-reorder");
  assert.equal(window.Sortable.get(timelineElement), undefined);
  const handle = timelineElement.querySelector(".reorder-handle");
  handle.dispatchEvent(new window.Event("pointerdown", { bubbles: true }));
  const sortable = window.Sortable.get(timelineElement);
  assert.ok(sortable, "Sortable initializes on first handle pointerdown");
  const actionTrigger = timelineElement.querySelector('[data-item-actions-trigger="1"]');
  const actionMenu = timelineElement.querySelector(".item-actions-menu");
  let popoverHidden = false;
  actionMenu.hidePopover = () => {
    popoverHidden = true;
  };
  const openToggle = new window.Event("toggle");
  openToggle.newState = "open";
  actionMenu.dispatchEvent(openToggle);
  timelineElement.setDragging(true);
  assert.equal(timelineElement.hasAttribute("data-dragging"), true);
  assert.equal(popoverHidden, true);
  const blockedAction = new window.MouseEvent("click", { bubbles: true, cancelable: true });
  actionTrigger.dispatchEvent(blockedAction);
  assert.equal(blockedAction.defaultPrevented, true);
  const handleClick = new window.MouseEvent("click", { bubbles: true, cancelable: true });
  handle.dispatchEvent(handleClick);
  assert.equal(handleClick.defaultPrevented, false);
  assert.equal(timelineElement.hasAttribute("aria-busy"), false);
  assert.notEqual(window.document.getElementById("reorder-status").textContent, "Saving order…");
  const duringDrag = new window.CustomEvent("htmx:beforeSwap", {
    detail: { target: timelineElement },
    cancelable: true,
  });
  window.document.dispatchEvent(duringDrag);
  assert.equal(duringDrag.defaultPrevented, true);
  timelineElement.setDragging(false);
  assert.equal(timelineElement.hasAttribute("data-dragging"), false);
  const allowedAction = new window.MouseEvent("click", { bubbles: true, cancelable: true });
  actionTrigger.dispatchEvent(allowedAction);
  assert.equal(allowedAction.defaultPrevented, false);
  const afterDrag = new window.CustomEvent("htmx:beforeSwap", {
    detail: { target: timelineElement },
    cancelable: true,
  });
  window.document.dispatchEvent(afterDrag);
  assert.equal(afterDrag.defaultPrevented, false);
  handle.dispatchEvent(new window.Event("pointerdown", { bubbles: true }));
  assert.ok(window.Sortable.get(timelineElement));
  dom.window.close();
});

test("collapsed watched groups reject incoming drops while expanded groups accept them", () => {
  const dom = new JSDOM(
    '<watchlist-reorder class="timeline"><p id="reorder-status"></p><article data-item-id="1"><button class="reorder-handle">Move 1</button></article><details><summary>Watched</summary><article data-item-id="2"></article></details><article data-item-id="3"></article></watchlist-reorder>',
    { url: "https://janus.example/watchlists/41", runScripts: "outside-only" },
  );
  const { window } = dom;
  window.eval(fs.readFileSync(path.join(root, "static/vendor/Sortable.min.js"), "utf8"));
  window.eval(`${pageEvents()}\n${moduleSource("static/app.js")}`);
  installReorderModules(window);
  const timelineElement = window.document.querySelector("watchlist-reorder");
  const group = window.document.querySelector("details");
  timelineElement
    .querySelector(".reorder-handle")
    .dispatchEvent(new window.Event("pointerdown", { bubbles: true }));
  const source = window.Sortable.get(timelineElement);
  const destination = window.Sortable.get(group);
  const moved = timelineElement.querySelector('[data-item-id="3"]');
  // Sortable 1.15 stores the wrapped put predicate as checkPut on option("group").
  const acceptsDrop = () => destination.option("group").checkPut(destination, source, moved, {});
  assert.equal(acceptsDrop(), false);
  group.open = true;
  assert.equal(acceptsDrop(), true);
  assert.deepEqual(
    [...timelineElement.querySelectorAll("article")].map((row) => row.dataset.itemId),
    ["1", "2", "3"],
  );
  dom.window.close();
});
