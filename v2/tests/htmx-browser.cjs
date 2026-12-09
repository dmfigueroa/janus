const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { openPage } = require("./playwright-session.cjs");
const { dialogModules } = require("./dialog-browser-modules.cjs");

const root = path.resolve(__dirname, "..");
const readStatic = (name) => fs.readFileSync(path.join(root, "static", name), "utf8");

function timeline(itemIds) {
  const rows = itemIds
    .map(
      (id) =>
        `<article data-item-id="${id}"><button class="reorder-handle">Move ${id}</button></article>`,
    )
    .join("");
  return `<watchlist-reorder class="timeline" hx-post="/reorder?query=first" hx-trigger="reorder" hx-target="this" hx-select=".timeline > *" hx-swap="innerHTML">${rows}</watchlist-reorder>`;
}

function page(itemIds) {
  return `<span id="reorder-recovery" hidden hx-get="" hx-trigger="reconcile" hx-target=".timeline" hx-select=".timeline > *" hx-swap="innerHTML"></span><form><input id="query" value="first" /></form>${timeline(itemIds).replace("</watchlist-reorder>", '<p id="reorder-status" role="status"></p></watchlist-reorder>')}`;
}

async function installReorderModules(page) {
  const groups = readStatic("watchlist-reorder-groups.js").replace(/^export /m, "");
  const reorder = readStatic("watchlist-reorder.js").replace(/^import .*;\n/, "");
  await page.evaluate(`(() => { ${groups}\n${reorder} })()`);
}

async function verifyReorder({ failPost, methods, status }) {
  const requests = [];
  const session = await openPage({
    markup: page([1, 2]),
    respond: async (request, response, body) => {
      requests.push({ method: request.method, headers: request.headers, body });
      if (failPost && request.method === "POST") {
        response.writeHead(500);
        response.end("Failed to save");
        return;
      }
      response.writeHead(200, { "content-type": "text/html" });
      response.end(page([2, 1]).replace('role="status"></p>', 'role="status">Order saved.</p>'));
    },
  });
  try {
    const page = session.page;
    await page.addScriptTag({ path: path.join(root, "static/vendor/htmx.min.js") });
    await page.addScriptTag({ path: path.join(root, "static/vendor/Sortable.min.js") });
    await page.addScriptTag({ path: path.join(root, "static/app.js") });
    await installReorderModules(page);

    await page.evaluate(() =>
      document
        .querySelector("button")
        .dispatchEvent(
          new KeyboardEvent("keydown", { key: "ArrowDown", altKey: true, bubbles: true }),
        ),
    );
    await page.waitForFunction(
      (status) =>
        document.getElementById("reorder-status").textContent === status &&
        !document.querySelector(".timeline").hasAttribute("aria-busy"),
      status,
    );
    assert.deepEqual(
      requests.map((request) => request.method),
      methods,
    );
    assert.equal(requests[0].headers["hx-request"], "true");
    assert.match(requests[0].headers["content-type"], /application\/x-www-form-urlencoded/);
    assert.equal(new URLSearchParams(requests[0].body).get("movedItemId"), "1");
    assert.equal(await page.evaluate(() => document.querySelector("article").dataset.itemId), "2");
    assert.equal(
      await page.evaluate(() => document.getElementById("reorder-status").textContent),
      status,
    );
    assert.equal(
      await page.evaluate(() => document.activeElement.closest("article").dataset.itemId),
      "1",
    );
    assert.equal(
      await page.evaluate(() => document.querySelector(".timeline").hasAttribute("aria-busy")),
      false,
    );
  } finally {
    await session.close();
  }
}

test("real HTMX uses hx-post and swaps server HTML without a follow-up GET", () =>
  verifyReorder({ failPost: false, methods: ["POST"], status: "Order saved." }));
test("real HTMX uses hx-get to recover from a failed save", () =>
  verifyReorder({
    failPost: true,
    methods: ["POST", "GET"],
    status: "Current order restored. Check the order before trying again.",
  }));

function detailPageHtml(mode) {
  const modes = {
    release: {
      timelineHtml: '<div class="timeline"><h2>2020</h2><article data-item-id="1"></article></div>',
      releaseChecked: "checked",
      customChecked: "",
    },
    custom: {
      timelineHtml: timeline([1, 2]),
      releaseChecked: "",
      customChecked: "checked",
    },
  };
  const { timelineHtml, releaseChecked, customChecked } = modes[mode];
  return `<main class="watchlist">
      <div class="watchlist-actions" data-watchlist-actions>
        <button type="button" class="watchlist-actions-trigger" data-watchlist-actions-trigger aria-label="Watchlist actions">More</button>
        <div id="watchlist-actions-menu" class="watchlist-actions-menu" popover="auto">
          <button type="button" class="watchlist-action-button" data-watchlist-dialog-open="edit" data-watchlist-dialog-trigger="header">Edit watchlist</button>
        </div>
      </div>
      ${timelineHtml}
    </main>
    <span id="watchlist-refresh" hidden hx-get="" hx-trigger="watchlist-saved from:body" hx-target=".watchlist" hx-select=".watchlist" hx-select-oob="#watchlist-form" hx-swap="outerHTML"></span>
    <p id="notification" role="status" hidden></p>
    <dialog id="watchlist-dialog">
      <form id="watchlist-form">
        <input id="watchlist-name" name="name" value="MCU" />
        <input type="radio" name="itemOrderMode" value="release" ${releaseChecked} />
        <input type="radio" name="itemOrderMode" value="custom" ${customChecked} />
      </form>
    </dialog>`;
}

test("real HTMX detail refresh updates timeline and edit dialog defaults via OOB swap", async () => {
  const session = await openPage({
    markup: detailPageHtml("release"),
    respond: async (_request, response) => {
      response.writeHead(200, { "content-type": "text/html" });
      response.end(detailPageHtml("custom"));
    },
  });
  try {
    const page = session.page;
    await page.addScriptTag({ path: path.join(root, "static/vendor/htmx.min.js") });
    await page.evaluate(`(() => { ${dialogModules("static/watchlist-dialog.js")} })()`);

    await page.evaluate(() => {
      const menuItem = document.querySelector('[data-watchlist-dialog-open="edit"]');
      menuItem.focus();
      menuItem.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));
    });
    await page.evaluate(() => {
      document.body.dispatchEvent(
        new CustomEvent("watchlist-saved", {
          bubbles: true,
          detail: { mode: "edit", message: "Changes saved successfully" },
        }),
      );
    });
    await page.waitForFunction(() => Boolean(document.querySelector("watchlist-reorder")));
    assert.equal(
      await page.evaluate(() => document.getElementById("watchlist-dialog").open),
      false,
    );
    await page.waitForFunction(() =>
      document.activeElement?.hasAttribute("data-watchlist-actions-trigger"),
    );
    await page.evaluate(() =>
      document
        .querySelector('[data-watchlist-dialog-open="edit"]')
        .dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true })),
    );
    assert.deepEqual(
      await page.evaluate(() => ({
        custom: document.querySelector('input[value="custom"]').checked,
        release: document.querySelector('input[value="release"]').checked,
      })),
      { custom: true, release: false },
    );
  } finally {
    await session.close();
  }
});
