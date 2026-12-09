const { test } = require("node:test");
const assert = require("node:assert/strict");
const { loadModule, openPage } = require("./playwright-session.cjs");

function itemRow(id, title) {
  return `<article data-item-id="${id}"><div class="item-content"><h3>${title}</h3></div><div class="item-controls"><div class="item-actions" data-item-actions="${id}"><button type="button" class="item-actions-trigger" data-item-actions-trigger="${id}" aria-label="More actions for ${title}" popovertarget="item-actions-menu-${id}">...</button><div id="item-actions-menu-${id}" class="item-actions-menu" popover="auto"><button type="button" class="item-action-button" data-item-edit-open="${id}" popovertarget="item-actions-menu-${id}" popovertargetaction="hide" hx-get="/watchlists/41/items/${id}/edit" hx-target="#item-edit-form" hx-select="#item-edit-form" hx-swap="outerHTML" hx-sync="#item-edit-dialog:replace" hx-vals="unset">Edit</button></div></div></div></article>`;
}

function detailHtml(rowsHtml, query = "") {
  return `<main class="watchlist"><header class="watchlist-header"><h1 tabindex="-1">Queue</h1></header><form class="watchlist-toolbar"><input id="query" name="query" value="${query}" /></form><div class="timeline">${rowsHtml}</div><span id="watchlist-refresh" hidden hx-get="" hx-trigger="watchlist-saved from:body, watchlist-item-saved from:body" hx-target=".watchlist" hx-select=".watchlist" hx-swap="outerHTML"></span><p id="notification" role="status" hidden></p><dialog id="item-edit-dialog" class="dialog" closedby="any" aria-labelledby="item-edit-dialog-title" aria-describedby="item-edit-dialog-help item-edit-form-error" data-item-edit-dialog><header class="dialog-header"><h2 id="item-edit-dialog-title">Edit watchlist item</h2><p id="item-edit-dialog-help">Update metadata.</p></header><button type="button" class="dialog-close" commandfor="item-edit-dialog" command="request-close" data-item-edit-dialog-close aria-label="Close edit dialog">X</button><form id="item-edit-form" class="dialog-form"></form></dialog></main>`;
}

function editFormHtml() {
  return `<form id="item-edit-form" class="dialog-form" method="post" action="/watchlists/41/items/101" hx-post="/watchlists/41/items/101" hx-target="#item-edit-form" hx-swap="outerHTML" hx-disabled-elt="#item-edit-dialog button" hx-indicator="#item-edit-form-pending" data-item-id="101"><input id="item-edit-title" name="title" type="text" value="Movie" required autofocus /><input id="item-edit-release-date" name="releaseDate" type="text" value="2024-01-01" placeholder="YYYY-MM-DD or YYYY" /><button type="button" data-clear-release-date>Clear date</button><input id="item-edit-poster" name="posterPath" type="text" value="/current.jpg" /><div data-poster-preview-wrap><img data-poster-preview src="https://image.tmdb.org/t/p/w500/current.jpg" alt="Poster preview for Movie" referrerpolicy="no-referrer" /></div><p id="item-edit-form-error" role="alert"></p><footer class="dialog-footer"><span id="item-edit-form-pending" class="htmx-indicator" role="status">Saving…</span><button type="button" commandfor="item-edit-dialog" command="request-close" data-item-edit-dialog-close>Cancel</button><button type="submit">Save</button></footer></form>`;
}

async function openStandalone(markup) {
  const session = await openPage({
    markup,
    respond: async (_request, response) => {
      response.writeHead(204);
      response.end();
    },
  });
  await loadModule(session.page, "/static/item-edit-dialog.js");
  return session;
}

const text = (page, id) => page.evaluate((id) => document.getElementById(id).textContent, id);
const value = (page, id) => page.evaluate((id) => document.getElementById(id).value, id);
const isOpen = (page, id) => page.evaluate((id) => document.getElementById(id).open, id);

function installForm(page) {
  return page.evaluate((html) => {
    document.getElementById("item-edit-form").outerHTML = html;
    document.dispatchEvent(
      new CustomEvent("htmx:afterSwap", {
        bubbles: true,
        detail: { target: document.getElementById("item-edit-form") },
      }),
    );
  }, editFormHtml());
}

function previewState(page) {
  return page.evaluate(() => {
    const wrap = document.querySelector("[data-poster-preview-wrap]");
    const image = document.querySelector("[data-poster-preview]");
    return {
      hidden: wrap.hidden,
      src: image.getAttribute("src"),
      hasSrc: image.hasAttribute("src"),
    };
  });
}

function typePoster(page, posterValue) {
  return page.evaluate((posterValue) => {
    const input = document.getElementById("item-edit-poster");
    input.value = posterValue;
    input.dispatchEvent(new Event("input", { bubbles: true }));
  }, posterValue);
}

test("edit dialog opens with native autofocus, updates no-referrer preview, clears date, and restores trigger focus", async () => {
  const session = await openStandalone(detailHtml(itemRow(101, "Movie")));
  try {
    const page = session.page;
    await page.evaluate(() => document.querySelector('[data-item-edit-open="101"]').click());
    await installForm(page);

    assert.equal(await isOpen(page, "item-edit-dialog"), true);
    assert.equal(await page.evaluate(() => document.activeElement?.id), "item-edit-title");
    assert.equal(
      await page.evaluate(() =>
        document.querySelector("[data-poster-preview]").getAttribute("referrerpolicy"),
      ),
      "no-referrer",
    );

    await typePoster(page, "/replacement.jpg");
    assert.deepEqual(await previewState(page), {
      hidden: false,
      src: "https://image.tmdb.org/t/p/w500/replacement.jpg",
      hasSrc: true,
    });
    await typePoster(page, "http://insecure.example/poster.jpg");
    assert.deepEqual(await previewState(page), { hidden: true, src: null, hasSrc: false });
    await typePoster(page, "https://images.example/safe.jpg");
    assert.deepEqual(await previewState(page), {
      hidden: false,
      src: "https://images.example/safe.jpg",
      hasSrc: true,
    });

    await page.evaluate(() => document.querySelector("[data-clear-release-date]").click());
    assert.equal(await value(page, "item-edit-release-date"), "");
    assert.equal(await page.evaluate(() => document.activeElement?.id), "item-edit-release-date");

    await page.evaluate(() => document.getElementById("item-edit-dialog").requestClose());
    assert.equal(await isOpen(page, "item-edit-dialog"), false);
    assert.equal(
      await page.evaluate(() =>
        document.activeElement?.matches('[data-item-actions-trigger="101"]'),
      ),
      true,
    );
  } finally {
    await session.close();
  }
});

test("in-flight htmx-request blocks cancel and transport failure retains drafts with role=alert", async () => {
  const session = await openStandalone(detailHtml(itemRow(101, "Movie")));
  try {
    const page = session.page;
    await page.evaluate(() => document.querySelector('[data-item-edit-open="101"]').click());
    await installForm(page);
    await page.evaluate(() => {
      document.getElementById("item-edit-title").value = "Unsaved Draft";
      document.getElementById("item-edit-form-pending").classList.add("htmx-request");
      document.getElementById("item-edit-dialog").requestClose();
    });
    assert.equal(await isOpen(page, "item-edit-dialog"), true);

    await page.evaluate(() => {
      document.getElementById("item-edit-form-pending").classList.remove("htmx-request");
      document.dispatchEvent(
        new CustomEvent("htmx:responseError", {
          bubbles: true,
          detail: { elt: document.getElementById("item-edit-form") },
        }),
      );
    });
    assert.equal(await isOpen(page, "item-edit-dialog"), true);
    assert.equal(await value(page, "item-edit-title"), "Unsaved Draft");
    assert.equal(
      await text(page, "item-edit-form-error"),
      "Failed to save changes. Please try again.",
    );

    await page.evaluate(() => document.getElementById("item-edit-dialog").requestClose());
    assert.equal(await isOpen(page, "item-edit-dialog"), false);
  } finally {
    await session.close();
  }
});

async function runHtmxEdit({ refreshedRows, query, expectedFocusId }) {
  const session = await openPage({
    markup: `${detailHtml(itemRow(101, "Movie"), query)}<script src="/static/vendor/htmx.min.js"></script>`,
    respond: async (request, response) => {
      if (request.url.endsWith("/edit")) {
        response.writeHead(200, { "content-type": "text/html" });
        response.end(editFormHtml());
        return;
      }
      if (request.method === "POST") {
        response.writeHead(204, {
          "HX-Trigger": JSON.stringify({
            "watchlist-item-saved": {
              watchlistId: 41,
              watchlistItemId: 101,
              message: "Changes saved successfully",
            },
          }),
        });
        response.end();
        return;
      }
      response.writeHead(200, { "content-type": "text/html" });
      response.end(detailHtml(refreshedRows, query));
    },
  });
  try {
    const page = session.page;
    await loadModule(page, "/static/item-edit-dialog.js");
    await page.evaluate(() => {
      window.__settles = 0;
      document.addEventListener("htmx:afterSettle", () => {
        window.__settles += 1;
      });
    });
    await page.evaluate(() => document.querySelector('[data-item-edit-open="101"]').click());
    await page.waitForFunction(() => window.__settles > 0);
    assert.equal(await isOpen(page, "item-edit-dialog"), true);

    await page.evaluate(() => {
      window.__watchlistSettled = 0;
      document.addEventListener("htmx:afterSettle", (event) => {
        if (event.detail.target?.matches?.(".watchlist")) window.__watchlistSettled += 1;
      });
      document
        .getElementById("item-edit-form")
        .dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    });
    await page.waitForFunction(() => window.__watchlistSettled > 0);
    await page.waitForFunction(() => document.getElementById("item-edit-dialog").open === false);
    const active = await page.evaluate(
      () =>
        document.activeElement?.getAttribute("data-item-actions-trigger") ||
        document.activeElement?.id ||
        "",
    );
    assert.equal(active, expectedFocusId);
  } finally {
    await session.close();
  }
}

test("real HTMX save reconciles detail view and restores focus to edited row trigger", () =>
  runHtmxEdit({ refreshedRows: itemRow(101, "Edited Movie"), query: "", expectedFocusId: "101" }));

test("real HTMX save falls back to search input when edited row moves out of active filter", () =>
  runHtmxEdit({
    refreshedRows: '<p role="status">No items match these filters.</p>',
    query: "Movie",
    expectedFocusId: "query",
  }));
