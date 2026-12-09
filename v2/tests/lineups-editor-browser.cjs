const { test } = require("node:test");
const assert = require("node:assert/strict");
const { boot, deleteFormHtml, editorFormHtml } = require("./lineups-harness.cjs");

test("editor validates empty name, filters watchlists, blocks Enter in search, and delete dialog autofocuses Cancel", async () => {
  const initial = [{ key: "custom-6", ref: "custom:6", name: "Friends", custom: true }];
  const session = await boot(initial);
  try {
    const page = session.page;
    await page.evaluate(() => document.querySelector('[data-lineup-editor-open="create"]').click());
    await page.evaluate((html) => {
      const target = document.getElementById("lineup-editor-form");
      target.outerHTML = html;
      document.dispatchEvent(
        new CustomEvent("htmx:afterSwap", { bubbles: true, detail: { target } }),
      );
    }, editorFormHtml());

    assert.deepEqual(
      await page.evaluate(() => ({
        open: document.getElementById("lineup-editor-dialog").open,
        focused: document.activeElement === document.getElementById("lineup-name"),
      })),
      { open: true, focused: true },
    );

    assert.equal(
      await page.evaluate(() => {
        const event = new Event("submit", { bubbles: true, cancelable: true });
        document.getElementById("lineup-editor-form").dispatchEvent(event);
        return event.defaultPrevented;
      }),
      true,
    );
    assert.deepEqual(
      await page.evaluate(() => ({
        invalid: document.getElementById("lineup-name").getAttribute("aria-invalid"),
        error: document.getElementById("lineup-name-error").textContent,
      })),
      { invalid: "true", error: "Enter a name for this lineup." },
    );

    assert.equal(
      await page.evaluate(() => {
        const event = new KeyboardEvent("keydown", {
          key: "Enter",
          bubbles: true,
          cancelable: true,
        });
        document.getElementById("lineup-watchlist-search").dispatchEvent(event);
        return event.defaultPrevented;
      }),
      true,
    );

    await page.evaluate(() => {
      const input = document.querySelector('input[value="4"]');
      input.checked = true;
      input.dispatchEvent(new Event("change", { bubbles: true }));
    });
    assert.equal(
      await page.evaluate(() => document.querySelector("[data-lineup-selected-count]").textContent),
      "1 selected",
    );

    await page.evaluate(() => {
      const search = document.getElementById("lineup-watchlist-search");
      search.value = "nomatch";
      search.dispatchEvent(new Event("input", { bubbles: true }));
    });
    assert.equal(
      await page.evaluate(() => document.querySelector("[data-lineup-no-matches]").hidden),
      false,
    );
    await page.evaluate(() => document.querySelector("[data-lineup-clear-filters]").click());
    assert.deepEqual(
      await page.evaluate(() => ({
        search: document.getElementById("lineup-watchlist-search").value,
        noMatchesHidden: document.querySelector("[data-lineup-no-matches]").hidden,
        pausedChecked: document.querySelector('input[value="4"]').checked,
      })),
      { search: "", noMatchesHidden: true, pausedChecked: true },
    );

    await page.evaluate(() => document.getElementById("lineup-editor-dialog").close());
    await page.waitForFunction(() =>
      document.activeElement?.matches('[data-lineup-editor-open="create"]'),
    );

    await page.evaluate(() =>
      document.querySelector('[data-lineup-delete-open="delete-6"]').click(),
    );
    await page.evaluate((html) => {
      const target = document.getElementById("lineup-delete-form");
      target.outerHTML = html;
      document.dispatchEvent(
        new CustomEvent("htmx:afterSwap", { bubbles: true, detail: { target } }),
      );
    }, deleteFormHtml());
    assert.deepEqual(
      await page.evaluate(() => ({
        open: document.getElementById("lineup-delete-dialog").open,
        focus: document.activeElement.textContent.trim(),
      })),
      { open: true, focus: "Cancel" },
    );
  } finally {
    await session.close();
  }
});
