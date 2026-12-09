const assert = require("node:assert/strict");
const fs = require("node:fs");
const http = require("node:http");
const path = require("node:path");
const { launchPinnedBrowser } = require("../../tools/playwright-browser.cjs");

const root = path.resolve(__dirname, "..");

function card(id, name) {
  return `<div class="watchlist-card"><label class="merge-toggle"><input class="merge-toggle-input" type="checkbox" value="${id}" /></label><a class="card-info" href="/watchlists/${id}">${name}</a><button type="button" class="card-menu-trigger">Menu</button></div>`;
}

function browse(cards) {
  return `<div id="watchlist-browse">${cards}</div>`;
}

function page(cards) {
  return `<!doctype html><html><head><meta name="htmx-config" content='{"disableInheritance":true}' /></head><body><main><watchlist-merge><header><h1 data-merge-title>My Lists</h1><button type="button" data-merge-enter>Merge lists</button><button type="button" data-merge-cancel hidden>Cancel</button><button type="button" data-merge-open hidden disabled>Merge</button><p data-merge-totals>2 watchlists, 3 items</p><p data-merge-hint hidden>Select watchlists to merge</p></header><watchlist-browser><form id="watchlist-search" hx-get="/watchlists" hx-target="#watchlist-browse" hx-select="#watchlist-browse" hx-swap="outerHTML" hx-trigger="submit"><input id="query" name="query" /></form>${browse(cards)}</watchlist-browser><dialog id="watchlist-merge-dialog" class="dialog" closedby="any"><form id="watchlist-merge-loader" hidden method="get" action="/watchlists/merge" hx-get="/watchlists/merge" hx-target="#watchlist-merge-form" hx-swap="outerHTML"></form><form id="watchlist-merge-form" class="dialog-form"></form></dialog></watchlist-merge></main><span id="watchlist-refresh" hidden hx-get="/watchlists" hx-trigger="watchlist-saved from:body" hx-target="#watchlist-browse" hx-select="#watchlist-browse" hx-swap="outerHTML"></span><div id="notification" role="status" hidden></div></body></html>`;
}

function hxDisabledElt(templateName) {
  const html = fs.readFileSync(path.join(root, "templates", templateName), "utf8");
  const match = html.match(/hx-disabled-elt="([^"]+)"/);
  assert.ok(match, `${templateName} must declare hx-disabled-elt`);
  return match[1];
}

function dialogForm(name = "") {
  return `<form id="watchlist-merge-form" class="dialog-form merge-form" method="post" action="/watchlists/merge" hx-post="/watchlists/merge" hx-target="#watchlist-merge-form" hx-swap="outerHTML" hx-disabled-elt="${hxDisabledElt("watchlist-merge-form.html")}" data-merge-loaded><button type="button" class="dialog-close" aria-label="Close dialog">Close</button><p data-merge-note></p><ol><li data-merge-row data-watchlist-id="41" data-watchlist-name="Alpha"><input type="hidden" name="sourceWatchlistIds" value="41" /><button type="button" data-merge-move="up" aria-label="Move Alpha up" disabled>Up</button><button type="button" data-merge-move="down" aria-label="Move Alpha down">Down</button></li><li data-merge-row data-watchlist-id="42" data-watchlist-name="Beta"><input type="hidden" name="sourceWatchlistIds" value="42" /><button type="button" data-merge-move="up" aria-label="Move Beta up">Up</button><button type="button" data-merge-move="down" aria-label="Move Beta down" disabled>Down</button></li></ol><input type="radio" name="targetMode" value="new" checked /><input id="new-watchlist-name" name="newWatchlistName" value="${name}" /><input type="radio" name="targetMode" value="existing" /><select id="merge-target-watchlist" name="targetWatchlistId"><option value="">Select target watchlist</option><option value="41">Alpha</option><option value="42">Beta</option></select><p data-merge-error role="alert" hidden></p><footer data-merge-footer><button type="button" commandfor="watchlist-merge-dialog" command="request-close">Cancel</button><button type="submit"><span class="submit-label-idle">Merge watchlists</span><span class="submit-label-busy">Merging...</span></button></footer></form>`;
}

const shell = `<form id="watchlist-merge-form" class="dialog-form"></form><div id="notification" role="status" hx-swap-oob="outerHTML"><span class="notification-message">Watchlists merged successfully</span></div>`;

function readBody(request) {
  return new Promise((resolve) => {
    let body = "";
    request.on("data", (chunk) => {
      body += chunk;
    });
    request.on("end", () => resolve(body));
  });
}

async function withPage(handler, run) {
  const server = http.createServer((request, response) => handler(request, response));
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const browser = await launchPinnedBrowser("chromium");
  const browserPage = await browser.newPage();
  try {
    await browserPage.goto(`http://127.0.0.1:${server.address().port}/watchlists`);
    await browserPage.addScriptTag({ path: path.join(root, "static/vendor/htmx.min.js") });
    await browserPage.addScriptTag({ path: path.join(root, "static/watchlist-merge.js") });
    await run(browserPage);
  } finally {
    await browserPage.close();
    await browser.close();
    server.close();
  }
}

function settled(page, id) {
  return page.evaluate(
    (id) =>
      new Promise((resolve) => {
        const listener = (event) => {
          if (id && event.detail?.target?.id !== id) return;
          document.removeEventListener("htmx:afterSettle", listener);
          resolve();
        };
        document.addEventListener("htmx:afterSettle", listener);
      }),
    id,
  );
}

function selectBoth(page) {
  return page.evaluate(() => {
    document.querySelector("[data-merge-enter]").click();
    document.querySelector('.merge-toggle-input[value="41"]').click();
    document.querySelector('.merge-toggle-input[value="42"]').click();
  });
}

module.exports = {
  card,
  dialogForm,
  page,
  readBody,
  selectBoth,
  settled,
  shell,
  withPage,
};
