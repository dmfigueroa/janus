const { test } = require("node:test");
const assert = require("node:assert/strict");
const {
  card,
  dialogForm,
  page,
  selectBoth,
  settled,
  shell,
  withPage,
} = require("./watchlist-merge-harness.cjs");

function mergeHandler(state, gate) {
  return async (request, response) => {
    const url = new URL(request.url, "http://127.0.0.1");
    if (request.method === "GET" && url.pathname === "/watchlists/merge") {
      response.writeHead(200, { "content-type": "text/html" }).end(dialogForm());
      return;
    }
    if (request.method === "POST") {
      state.posted = await new Promise((resolve) => {
        let body = "";
        request.on("data", (chunk) => (body += chunk)).on("end", () => resolve(body));
      });
      if (state.failOnce) {
        state.failOnce = false;
        response.writeHead(200, { "content-type": "text/html" }).end(dialogForm("Queue"));
        return;
      }
      await gate;
      response
        .writeHead(200, {
          "content-type": "text/html",
          "hx-trigger": '{"merge-finished":true,"watchlist-saved":{"mode":"merge"}}',
        })
        .end(shell);
      return;
    }
    const cards = state.posted ? card(44, "Queue") : `${card(41, "Alpha")}${card(42, "Beta")}`;
    response.writeHead(200, { "content-type": "text/html" }).end(page(cards));
  };
}

function openDialog(page) {
  const opened = settled(page, "watchlist-merge-form");
  const clicked = page.evaluate(() => document.querySelector("[data-merge-open]").click());
  return Promise.all([clicked, opened]);
}

async function reorderFirstRow(page) {
  await page.evaluate(() => document.querySelector('[aria-label="Move Alpha down"]').click());
  assert.deepEqual(
    await page.evaluate(() =>
      [...document.querySelectorAll("[data-merge-row]")].map((row) => row.dataset.watchlistId),
    ),
    ["42", "41"],
  );
  assert.equal(
    await page.evaluate(() => document.querySelector('[aria-label="Move Beta up"]').disabled),
    true,
  );
}

async function assertDraftErrors(page) {
  await page.evaluate(() => document.querySelector("#watchlist-merge-form").requestSubmit());
  assert.equal(
    await page.evaluate(() => document.querySelector("[data-merge-error]").textContent),
    "Please enter a name for the new watchlist",
  );
  assert.equal(
    await page.evaluate(() => document.getElementById("watchlist-merge-dialog").open),
    true,
  );

  await page.evaluate(() => {
    document.querySelector("#new-watchlist-name").value = "Queue";
    document.querySelector('input[value="new"]').checked = false;
    document.querySelector('input[value="existing"]').checked = true;
    document.querySelector("#merge-target-watchlist").value = "";
    document
      .querySelector("#watchlist-merge-form")
      .dispatchEvent(new Event("change", { bubbles: true }));
    document.querySelector("#watchlist-merge-form").requestSubmit();
  });
  assert.equal(
    await page.evaluate(() => document.querySelector("[data-merge-error]").textContent),
    "Please select a target watchlist",
  );
}

async function assertFailedSaveKeepsDraft(page) {
  const failed = settled(page, "watchlist-merge-form");
  await page.evaluate(() => {
    document.querySelector('input[value="existing"]').checked = false;
    document.querySelector('input[value="new"]').checked = true;
    document.querySelector("#watchlist-merge-form").requestSubmit();
  });
  await failed;
  assert.equal(
    await page.evaluate(() => document.querySelector("#new-watchlist-name").value),
    "Queue",
  );
  assert.equal(
    await page.evaluate(() => document.getElementById("watchlist-merge-dialog").open),
    true,
  );
}

async function assertPendingLock(page, release) {
  const pending = settled(page);
  await page.evaluate(() => document.querySelector("#watchlist-merge-form").requestSubmit());
  await page.waitForFunction(
    () => document.querySelector("[data-merge-footer]")?.getAttribute("aria-busy") === "true",
  );
  assert.equal(
    await page.evaluate(() =>
      document.getElementById("watchlist-merge-dialog").getAttribute("closedby"),
    ),
    "none",
  );
  assert.deepEqual(
    await page.evaluate(() => {
      const controls = [
        ...document.querySelectorAll(
          "#watchlist-merge-form input, #watchlist-merge-form button, #watchlist-merge-form select",
        ),
      ];
      return { count: controls.length, allDisabled: controls.every((control) => control.disabled) };
    }),
    { count: 13, allDisabled: true },
  );
  release();
  await pending;
  assert.equal(
    await page.evaluate(() => document.getElementById("watchlist-merge-dialog").open),
    false,
  );
  assert.equal(
    await page.evaluate(() => document.querySelector("[data-merge-title]").textContent),
    "My Lists",
  );
  assert.equal(
    await page.evaluate(() => document.getElementById("notification").textContent),
    "Watchlists merged successfully",
  );
}

test("dialog reorders, keeps a failed draft, locks pending controls, and reconciles success", async () => {
  const state = { failOnce: true, posted: "" };
  let release;
  const gate = new Promise((resolve) => {
    release = resolve;
  });
  await withPage(mergeHandler(state, gate), async (page) => {
    await selectBoth(page);
    await openDialog(page);
    await reorderFirstRow(page);
    await assertDraftErrors(page);
    await assertFailedSaveKeepsDraft(page);
    assert.match(state.posted, /sourceWatchlistIds=42/);
    await assertPendingLock(page, release);
  });
});
