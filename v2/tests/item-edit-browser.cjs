const { test } = require("node:test");
const assert = require("node:assert/strict");
const { JSDOM } = require("jsdom");
const fs = require("node:fs");
const http = require("node:http");
const path = require("node:path");

const {
  patchCssEscape,
  patchHtmlDialogElement,
  patchXPathEvaluate,
} = require("./jsdom-polyfills.cjs");
const { evalDialogEntry } = require("./dialog-browser-modules.cjs");
const root = path.resolve(__dirname, "..");

function itemRow(id, title) {
  return `<article data-item-id="${id}"><div class="item-content"><h3>${title}</h3></div><div class="item-controls"><div class="item-actions" data-item-actions="${id}"><button type="button" class="item-actions-trigger" data-item-actions-trigger="${id}" aria-label="More actions for ${title}" popovertarget="item-actions-menu-${id}">...</button><div id="item-actions-menu-${id}" class="item-actions-menu" popover="auto"><button type="button" class="item-action-button" commandfor="item-edit-dialog" command="show-modal" data-item-edit-open="${id}" popovertarget="item-actions-menu-${id}" popovertargetaction="hide" hx-get="/watchlists/41/items/${id}/edit" hx-target="#item-edit-form" hx-select="#item-edit-form" hx-swap="outerHTML" hx-sync="#item-edit-dialog:replace" hx-vals="unset">Edit</button></div></div></div></article>`;
}

function detailHtml(rowsHtml, query = "") {
  return `<main class="watchlist"><header class="watchlist-header"><h1 tabindex="-1">Queue</h1></header><form class="watchlist-toolbar"><input id="query" name="query" value="${query}" /></form><div class="timeline">${rowsHtml}</div></main><span id="watchlist-refresh" hidden hx-get="" hx-trigger="watchlist-saved from:body, watchlist-item-saved from:body" hx-target=".watchlist" hx-select=".watchlist" hx-swap="outerHTML"></span><p id="notification" role="status" hidden></p><dialog id="item-edit-dialog" class="dialog" closedby="any" aria-labelledby="item-edit-dialog-title" aria-describedby="item-edit-dialog-help item-edit-form-error" data-item-edit-dialog><header class="dialog-header"><h2 id="item-edit-dialog-title">Edit watchlist item</h2><p id="item-edit-dialog-help">Update metadata.</p></header><button type="button" class="dialog-close" commandfor="item-edit-dialog" command="request-close" data-item-edit-dialog-close aria-label="Close edit dialog">X</button><form id="item-edit-form" class="dialog-form"></form></dialog>`;
}

function editFormHtml() {
  return `<form id="item-edit-form" class="dialog-form" method="post" action="/watchlists/41/items/101" hx-post="/watchlists/41/items/101" hx-target="#item-edit-form" hx-swap="outerHTML" hx-disabled-elt="#item-edit-dialog button" hx-indicator="#item-edit-form-pending" data-item-id="101"><input id="item-edit-title" name="title" type="text" value="Movie" required autofocus /><input id="item-edit-release-date" name="releaseDate" type="text" value="2024-01-01" /><button type="button" data-clear-release-date data-clear-target="#item-edit-release-date">Clear date</button><input id="item-edit-poster" name="posterPath" type="text" value="/current.jpg" hx-get="/watchlists/poster-preview" hx-trigger="input" hx-target="#item-edit-poster-preview" hx-swap="outerHTML" /><div id="item-edit-poster-preview" data-poster-preview-wrap><img data-poster-preview src="/img?s=w500&amp;u=https%3A%2F%2Fimage.tmdb.org%2Ft%2Fp%2Fw500%2Fcurrent.jpg" alt="Poster preview" referrerpolicy="no-referrer" /></div><p id="item-edit-form-error" role="alert"></p><footer class="dialog-footer"><span id="item-edit-form-pending" class="htmx-indicator" role="status">Saving…</span><button type="button" commandfor="item-edit-dialog" command="request-close">Cancel</button><button type="submit">Save</button></footer></form>`;
}

function patchDom(window) {
  patchCssEscape(window);
  patchXPathEvaluate(window);
  patchHtmlDialogElement(window);
}

test("edit dialog opens via commandfor, clears date, blocks cancel while pending, and restores menu trigger focus", () => {
  const dom = new JSDOM(detailHtml(itemRow(101, "Movie")), {
    url: "https://janus.example/watchlists/41",
    runScripts: "outside-only",
  });
  const { window } = dom;
  patchDom(window);
  evalDialogEntry(window);
  const trigger = window.document.querySelector('[data-item-actions-trigger="101"]');
  window.document.querySelector('[data-item-edit-open="101"]').click();
  window.document.getElementById("item-edit-form").outerHTML = editFormHtml();
  window.document.dispatchEvent(
    new window.CustomEvent("htmx:afterSwap", {
      bubbles: true,
      detail: { target: window.document.getElementById("item-edit-form") },
    }),
  );

  const dialog = window.document.getElementById("item-edit-dialog");
  assert.equal(dialog.open, true);
  assert.equal(window.document.activeElement.id, "item-edit-title");

  dialog.querySelector("[data-clear-release-date]").click();
  assert.equal(window.document.getElementById("item-edit-release-date").value, "");
  assert.equal(window.document.activeElement.id, "item-edit-release-date");

  const pending = window.document.getElementById("item-edit-form-pending");
  pending.classList.add("htmx-request");
  dialog.requestClose();
  assert.equal(dialog.open, true);
  pending.classList.remove("htmx-request");

  dialog.requestClose();
  assert.equal(dialog.open, false);
  assert.equal(window.document.activeElement, trigger);
  dom.window.close();
});

test("real HTMX edit updates poster preview from server, closes via dialog-close, and refreshes detail view", async () => {
  const server = http.createServer((request, response) => {
    if (request.url.startsWith("/watchlists/poster-preview")) {
      response.writeHead(200, { "Content-Type": "text/html" });
      response.end(
        '<div id="item-edit-poster-preview" data-poster-preview-wrap><img data-poster-preview src="/img?s=w500&amp;u=https%3A%2F%2Fimage.tmdb.org%2Ft%2Fp%2Fw500%2Freplacement.jpg" referrerpolicy="no-referrer" /></div>',
      );
      return;
    }
    if (request.url.endsWith("/edit")) {
      response.writeHead(200, { "Content-Type": "text/html" });
      response.end(editFormHtml());
      return;
    }
    if (request.method === "POST") {
      response.writeHead(200, {
        "Content-Type": "text/html",
        "HX-Reswap": "none",
        "HX-Trigger": JSON.stringify({
          "watchlist-item-saved": { watchlistId: 41, watchlistItemId: 101 },
          "dialog-close": "#item-edit-dialog",
        }),
      });
      response.end(
        '<div id="notification" hx-swap-oob="outerHTML">Changes saved successfully</div>',
      );
      return;
    }
    response.writeHead(200, { "Content-Type": "text/html" });
    response.end(detailHtml(itemRow(101, "Edited Movie")));
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const dom = new JSDOM(detailHtml(itemRow(101, "Movie")), {
    url: `http://127.0.0.1:${server.address().port}/watchlists/41`,
    runScripts: "outside-only",
  });
  try {
    const { window } = dom;
    patchDom(window);
    window.eval(fs.readFileSync(path.join(root, "static/vendor/htmx.min.js"), "utf8"));
    evalDialogEntry(window);
    await new Promise((resolve) => window.setTimeout(resolve, 20));
    const formSettled = new Promise((resolve) =>
      window.document.addEventListener("htmx:afterSettle", resolve, { once: true }),
    );
    window.document.querySelector('[data-item-edit-open="101"]').click();
    await formSettled;
    assert.equal(window.document.getElementById("item-edit-dialog").open, true);

    const previewSettled = new Promise((resolve) =>
      window.document.addEventListener("htmx:afterSettle", resolve, { once: true }),
    );
    const posterInput = window.document.getElementById("item-edit-poster");
    posterInput.value = "/replacement.jpg";
    posterInput.dispatchEvent(new window.Event("input", { bubbles: true }));
    await previewSettled;
    assert.equal(
      window.document.querySelector("[data-poster-preview]").getAttribute("src"),
      "/img?s=w500&u=https%3A%2F%2Fimage.tmdb.org%2Ft%2Fp%2Fw500%2Freplacement.jpg",
    );

    const refreshSettled = new Promise((resolve) => {
      const listener = (event) => {
        if (event.detail.target.matches(".watchlist")) {
          window.document.removeEventListener("htmx:afterSettle", listener);
          resolve();
        }
      };
      window.document.addEventListener("htmx:afterSettle", listener);
    });
    window.document
      .getElementById("item-edit-form")
      .dispatchEvent(new window.Event("submit", { bubbles: true, cancelable: true }));
    await refreshSettled;
    assert.equal(window.document.getElementById("item-edit-dialog").open, false);
    assert.equal(
      window.document.getElementById("notification").textContent,
      "Changes saved successfully",
    );
    assert.equal(window.document.querySelector("h3").textContent, "Edited Movie");
  } finally {
    dom.window.close();
    await new Promise((resolve) => server.close(resolve));
  }
});
