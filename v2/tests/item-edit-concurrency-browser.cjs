const { test } = require("node:test");
const assert = require("node:assert/strict");
const { loadModule, openPage } = require("./playwright-session.cjs");

function itemRow(id, title) {
  return `<article data-item-id="${id}"><button type="button" class="reorder-handle">Move</button><div class="item-content"><h3>${title}</h3></div><div class="item-controls"><div class="item-actions" data-item-actions="${id}"><button type="button" class="item-actions-trigger" data-item-actions-trigger="${id}" aria-label="More actions for ${title}" popovertarget="item-actions-menu-${id}">...</button><div id="item-actions-menu-${id}" class="item-actions-menu" popover="auto"><button type="button" class="item-action-button" data-item-edit-open="${id}" popovertarget="item-actions-menu-${id}" popovertargetaction="hide" hx-get="/watchlists/41/items/${id}/edit" hx-target="#item-edit-form" hx-select="#item-edit-form" hx-swap="outerHTML" hx-sync="#item-edit-dialog:replace" hx-vals="unset">Edit</button></div></div></div></article>`;
}

function customOrderPage(rowsHtml) {
  return `<!doctype html><html><head><meta name="htmx-config" content='{"disableInheritance":true}' /></head><body><main class="watchlist"><watchlist-reorder class="timeline" hx-post="/watchlists/41/reorder?query=&unwatched=true" hx-trigger="reorder" hx-target="this" hx-select=".timeline > *" hx-swap="innerHTML" hx-vals='{"movedItemId":"101"}'><p id="reorder-status" role="status"></p>${rowsHtml}</watchlist-reorder></main><dialog id="item-edit-dialog" class="dialog" closedby="any" data-item-edit-dialog><form id="item-edit-form" class="dialog-form"></form></dialog><script src="/static/vendor/Sortable.min.js"></script><script src="/static/vendor/htmx.min.js"></script></body></html>`;
}

function editFormHtml(id, title) {
  return `<form id="item-edit-form" class="dialog-form" method="post" action="/watchlists/41/items/${id}" hx-post="/watchlists/41/items/${id}" hx-target="#item-edit-form" hx-swap="outerHTML" data-item-id="${id}"><input id="item-edit-title" name="title" type="text" value="${title}" required autofocus /><p id="item-edit-form-error" role="alert"></p><footer class="dialog-footer"><button type="button" commandfor="item-edit-dialog" command="request-close" data-item-edit-dialog-close>Cancel</button><button type="submit">Save</button></footer></form>`;
}

async function installModules(page) {
  await loadModule(page, "/static/watchlist-reorder.js");
  await loadModule(page, "/static/item-edit-dialog.js");
  await page.waitForFunction(() => customElements.get("watchlist-reorder"));
}

function nextSettle(page) {
  return page
    .evaluate(() => {
      window.__settles = 0;
      document.addEventListener("htmx:afterSettle", () => {
        window.__settles += 1;
      });
    })
    .then(() => page.waitForFunction(() => window.__settles > 0));
}

test("custom-order watchlist-reorder container loads item edit form without inherited hx-select or hx-vals", async () => {
  const seenUrls = [];
  const session = await openPage({
    markup: customOrderPage(itemRow(101, "Custom Ordered Movie")),
    respond: async (request, response) => {
      seenUrls.push(request.url);
      response.writeHead(200, { "content-type": "text/html" });
      response.end(editFormHtml(101, "Custom Ordered Movie"));
    },
  });
  try {
    await installModules(session.page);
    const settled = nextSettle(session.page);
    await session.page.evaluate(() =>
      document.querySelector('[data-item-actions-trigger="101"]').click(),
    );
    await session.page.evaluate(() =>
      document.querySelector('[data-item-edit-open="101"]').click(),
    );
    await settled;

    assert.deepEqual(seenUrls, ["/watchlists/41/items/101/edit"]);
    assert.equal(
      await session.page.evaluate(() => document.getElementById("item-edit-dialog").open),
      true,
    );
    assert.equal(
      await session.page.evaluate(() => document.getElementById("item-edit-title").value),
      "Custom Ordered Movie",
    );
  } finally {
    await session.close();
  }
});

test("rapid Edit clicks replace prior in-flight GET and prevent stale responses from overwriting the open editor", async () => {
  let releaseFirst;
  const firstResponseReady = new Promise((resolve) => {
    releaseFirst = resolve;
  });
  const session = await openPage({
    markup: customOrderPage(`${itemRow(101, "Item A")}${itemRow(102, "Item B")}`),
    respond: async (request, response) => {
      if (request.url.endsWith("/101/edit")) await firstResponseReady;
      const id = request.url.endsWith("/101/edit") ? 101 : 102;
      const title = id === 101 ? "Item A" : "Item B";
      response.writeHead(200, { "content-type": "text/html" });
      response.end(editFormHtml(id, title));
    },
  });
  try {
    await installModules(session.page);
    await session.page.evaluate(() =>
      document.querySelector('[data-item-actions-trigger="101"]').click(),
    );
    await session.page.evaluate(() =>
      document.querySelector('[data-item-edit-open="101"]').click(),
    );
    await new Promise((resolve) => setTimeout(resolve, 15));

    const secondSettled = nextSettle(session.page);
    await session.page.evaluate(() =>
      document.querySelector('[data-item-actions-trigger="102"]').click(),
    );
    await session.page.evaluate(() =>
      document.querySelector('[data-item-edit-open="102"]').click(),
    );
    await secondSettled;

    assert.equal(
      await session.page.evaluate(() => document.getElementById("item-edit-dialog").open),
      true,
    );
    assert.equal(
      await session.page.evaluate(() => document.getElementById("item-edit-form").dataset.itemId),
      "102",
    );
    await session.page.evaluate(() => {
      document.getElementById("item-edit-title").value = "Item B Draft";
    });

    releaseFirst();
    await new Promise((resolve) => setTimeout(resolve, 40));

    assert.equal(
      await session.page.evaluate(() => document.getElementById("item-edit-form").dataset.itemId),
      "102",
    );
    assert.equal(
      await session.page.evaluate(() => document.getElementById("item-edit-title").value),
      "Item B Draft",
    );

    const stale = await session.page.evaluate(() => {
      const event = new CustomEvent("htmx:beforeSwap", {
        cancelable: true,
        detail: {
          elt: document.querySelector('[data-item-edit-open="101"]'),
          xhr: { id: "stale" },
          shouldSwap: true,
        },
      });
      document.dispatchEvent(event);
      return { prevented: event.defaultPrevented, shouldSwap: event.detail.shouldSwap };
    });
    assert.equal(stale.prevented, true);
    assert.equal(stale.shouldSwap, false);
  } finally {
    releaseFirst();
    await session.close();
  }
});
