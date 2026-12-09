const assert = require("node:assert/strict");
const fs = require("node:fs");
const http = require("node:http");
const path = require("node:path");
const { launchPinnedBrowser } = require("../../tools/playwright-browser.cjs");
const { dialogModules } = require("./dialog-browser-modules.cjs");

const root = path.resolve(__dirname, "..");
const NAME = "Café 東京 <collection>";
const NAME_ATTR = "Café 東京 &lt;collection&gt;";

function hxDisabledElt(templateName) {
  const html = fs.readFileSync(path.join(root, "templates", templateName), "utf8");
  const match = html.match(/hx-disabled-elt="([^"]+)"/);
  assert.ok(match, `${templateName} must declare hx-disabled-elt`);
  return match[1];
}

function pageDocument() {
  return `<!doctype html><html><head><meta name="htmx-config" content='{"disableInheritance":true}' /></head><body><main class="watchlist"><h1>Queue</h1><div class="watchlist-actions" data-watchlist-actions><button type="button" class="watchlist-actions-trigger" data-watchlist-actions-trigger>Menu</button><div id="watchlist-actions-menu" popover="auto"><button type="button" class="watchlist-action-button watchlist-action-danger" data-watchlist-delete-open popovertarget="watchlist-actions-menu" popovertargetaction="hide" hx-get="/watchlists/41/delete?surface=detail" hx-target="#watchlist-delete-form" hx-select="#watchlist-delete-form" hx-swap="outerHTML">Delete watchlist</button></div></div></main><p id="notification" role="status" hidden></p><p id="request-error" role="alert" hidden>Request failed.</p><dialog id="watchlist-delete-dialog" class="dialog" role="alertdialog" closedby="any" aria-labelledby="watchlist-delete-title" aria-describedby="watchlist-delete-description"><form id="watchlist-delete-form" class="dialog-form"></form></dialog></body></html>`;
}

function formHtml() {
  return `<form id="watchlist-delete-form" class="dialog-form watchlist-delete-form" method="post" action="/watchlists/41/delete" hx-post="/watchlists/41/delete" hx-target="#watchlist-delete-form" hx-swap="outerHTML" hx-disabled-elt="${hxDisabledElt("watchlist-delete-form.html")}" data-watchlist-delete-form data-watchlist-name="${NAME_ATTR}" data-fallback-error="Failed to delete watchlist. Please try again."><header class="dialog-header"><h2 id="watchlist-delete-title">Delete watchlist?</h2><p id="watchlist-delete-description">This permanently deletes this watchlist and all its items. This cannot be undone.</p></header><input type="hidden" name="surface" value="detail" /><div class="delete-name-box"><p class="delete-name">${NAME_ATTR}</p><button type="button" class="delete-copy-button" aria-label="Copy watchlist name" data-watchlist-delete-copy>Copy</button></div><p class="delete-copy-status" role="status" data-watchlist-delete-copy-status></p><label for="watchlist-delete-confirm">Type the watchlist name to confirm</label><input id="watchlist-delete-confirm" type="text" autofocus data-watchlist-delete-confirm /><p class="form-error" role="alert" data-watchlist-delete-error hidden></p><footer class="dialog-footer" data-watchlist-delete-footer><button type="button" class="button-secondary" commandfor="watchlist-delete-dialog" command="request-close" data-watchlist-delete-cancel>Cancel</button><button type="submit" class="button-danger" data-watchlist-delete-submit disabled><span class="submit-label-idle">Delete watchlist</span><span class="submit-label-busy">Deleting…</span></button></footer></form>`;
}

async function withPage(routes, run) {
  const server = http.createServer(async (req, res) => {
    const handler = routes[`${req.method} ${req.url}`];
    if (handler) return handler(req, res);
    if (req.method === "GET" && req.url === "/watchlists/41") {
      return res.writeHead(200, { "content-type": "text/html" }).end(pageDocument());
    }
    return res.writeHead(404).end();
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const browser = await launchPinnedBrowser("chromium");
  const page = await browser.newPage();
  try {
    await page.goto(`http://127.0.0.1:${server.address().port}/watchlists/41`);
    await page.addScriptTag({ path: path.join(root, "static/vendor/htmx.min.js") });
    await page.evaluate(
      dialogModules("static/item-edit-fields.js", "static/watchlist-delete-dialog.js"),
    );
    await run(page);
  } finally {
    await page.close();
    await browser.close();
    server.close();
  }
}

function settled(page) {
  return page.evaluate(
    () =>
      new Promise((resolve) => {
        document.addEventListener("htmx:afterSettle", () => resolve(), { once: true });
      }),
  );
}

async function openDialog(page) {
  const ready = settled(page);
  await page.evaluate(() => document.querySelector("[data-watchlist-delete-open]").click());
  await ready;
  return page.evaluate(() => document.getElementById("watchlist-delete-dialog").open);
}

module.exports = { NAME, formHtml, openDialog, withPage };
