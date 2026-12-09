const { test } = require("node:test");
const assert = require("node:assert/strict");
const { openReorderPage, page, timeline } = require("./reorder-browser-fixtures.cjs");

test("keyboard reorder saves intent and restores authoritative order and focus after failure", async () => {
  const markup = page([1, 2]);
  const session = await openReorderPage(markup, {
    reorder: {
      ok: true,
      text: markup.replace('role="status"></p>', 'role="status">Stale anchor</p>'),
    },
    reconcile: { ok: true, text: markup },
  });
  try {
    const immediate = await session.page.evaluate(() => {
      const button = document.querySelector("button");
      button.focus();
      button.dispatchEvent(
        new KeyboardEvent("keydown", { key: "ArrowDown", altKey: true, bubbles: true }),
      );
      const swap = new CustomEvent("htmx:beforeSwap", {
        detail: { target: document.querySelector("watchlist-reorder") },
        cancelable: true,
      });
      document.dispatchEvent(swap);
      return {
        prevented: swap.defaultPrevented,
        first: document.querySelector("article").dataset.itemId,
        status: document.getElementById("reorder-status").textContent,
      };
    });
    assert.deepEqual(immediate, { prevented: true, first: "2", status: "Saving order…" });

    await session.page.waitForFunction(() =>
      /Stale anchor/.test(document.getElementById("reorder-status")?.textContent ?? ""),
    );
    const calls = await session.page.evaluate(() => window.__calls);
    assert.deepEqual(JSON.parse(calls[0].options.body), {
      movedItemId: "1",
      referenceItemId: "2",
      position: "after",
    });
    assert.equal(calls.length, 1);
    assert.equal(
      await session.page.evaluate(() => document.querySelector("article").dataset.itemId),
      "1",
    );
    assert.equal(
      await session.page.evaluate(() => document.activeElement.closest("article").dataset.itemId),
      "1",
    );
  } finally {
    await session.close();
  }
});

test("drops submit the visible anchor and preserve filters, scroll and focus on success", async () => {
  const session = await openReorderPage(
    page([1, 2]),
    {
      reorder: {
        ok: true,
        text: timeline([2, 1]).replace(
          "</watchlist-reorder>",
          '<p id="reorder-status">Order saved.</p></watchlist-reorder>',
        ),
      },
      reconcile: { ok: true, text: timeline([2, 1]) },
    },
    { scrollY: 420 },
  );
  try {
    assert.deepEqual(
      await session.page.evaluate(() => {
        const timelineElement = document.querySelector("watchlist-reorder");
        const first = timelineElement.querySelector('[data-item-id="1"]');
        const second = timelineElement.querySelector('[data-item-id="2"]');
        timelineElement.insertBefore(second, first);
        timelineElement.saveDrop(second);
        return [...timelineElement.querySelectorAll("article")].map((row) => row.dataset.itemId);
      }),
      ["2", "1"],
    );
    await session.page.waitForFunction(
      () => document.getElementById("reorder-status")?.textContent === "Order saved.",
    );
    const calls = await session.page.evaluate(() => window.__calls);
    assert.deepEqual(JSON.parse(calls[0].options.body), {
      movedItemId: "2",
      referenceItemId: "1",
      position: "before",
    });
    assert.equal(calls.length, 1);
    assert.deepEqual(
      await session.page.evaluate(() => ({
        search: new URL(window.__calls[0].url, window.location.href).search,
        locationSearch: window.location.search,
        query: document.getElementById("query").value,
        status: document.getElementById("reorder-status").textContent,
        scrolled: window.__scrolled,
        focus: document.activeElement.closest("article").dataset.itemId,
      })),
      {
        search: "?query=first",
        locationSearch: "?query=first",
        query: "first",
        status: "Order saved.",
        scrolled: [420],
        focus: "2",
      },
    );
  } finally {
    await session.close();
  }
});

test("failed reconciliation requests a refresh instead of implying a saved order", async () => {
  const session = await openReorderPage(page([1, 2]), { reorder: { ok: false } });
  try {
    await session.page.evaluate(() =>
      document
        .querySelector("button")
        .dispatchEvent(
          new KeyboardEvent("keydown", { key: "ArrowDown", altKey: true, bubbles: true }),
        ),
    );
    await session.page.waitForFunction(() =>
      /Refresh before reordering again/.test(
        document.getElementById("reorder-status")?.textContent ?? "",
      ),
    );
    assert.equal(
      await session.page.evaluate(() => document.querySelector("button").disabled),
      true,
    );
  } finally {
    await session.close();
  }
});
