const http = require("node:http");
const path = require("node:path");
const { launchPinnedBrowser } = require("../../tools/playwright-browser.cjs");
const { dialogModules } = require("./dialog-browser-modules.cjs");

const root = path.resolve(__dirname, "..");

function itemRow(id, title, parent) {
  const removeLabel = parent ? "Remove episode" : "Remove item";
  const parentButton = parent
    ? `<button type="button" class="item-action-button" data-item-remove-open="parent" data-item-remove-id="${id}" popovertarget="item-actions-menu-${id}" popovertargetaction="hide" hx-get="/watchlists/41/items/${id}/remove-parent" hx-target="#item-remove-form" hx-select="#item-remove-form" hx-swap="outerHTML" hx-sync="#item-remove-dialog:replace" hx-vals="unset">Remove show</button>`
    : "";
  return `<article data-item-id="${id}"><div class="item-content"><h3>${title}</h3></div><div class="item-controls"><div class="item-actions" data-item-actions="${id}"><button type="button" class="item-actions-trigger" data-item-actions-trigger="${id}" aria-label="More actions for ${title}" popovertarget="item-actions-menu-${id}">...</button><div id="item-actions-menu-${id}" class="item-actions-menu" popover="auto"><button type="button" class="item-action-button" data-item-remove-open="item" data-item-remove-id="${id}" popovertarget="item-actions-menu-${id}" popovertargetaction="hide" hx-get="/watchlists/41/items/${id}/remove" hx-target="#item-remove-form" hx-select="#item-remove-form" hx-swap="outerHTML" hx-sync="#item-remove-dialog:replace" hx-vals="unset">${removeLabel}</button>${parentButton}</div></div></div></article>`;
}

function pageDocument(rowsHtml, query = "") {
  return `<!doctype html><html><head><meta name="htmx-config" content='{"disableInheritance":true}' /></head><body><main class="watchlist"><header class="watchlist-header"><h1 tabindex="-1">Queue</h1></header><form class="watchlist-toolbar"><input id="query" name="query" value="${query}" /></form><div class="timeline">${rowsHtml}</div></main><span id="watchlist-refresh" hidden hx-get="" hx-trigger="watchlist-saved from:body, watchlist-item-saved from:body, watchlist-item-removed from:body" hx-target=".watchlist" hx-select=".watchlist" hx-swap="outerHTML"></span><p id="notification" role="status" hidden></p><p id="request-error" role="alert" hidden>Request failed.</p><dialog id="item-remove-dialog" class="dialog" role="alertdialog" closedby="any" aria-labelledby="item-remove-title" aria-describedby="item-remove-description" data-item-remove-dialog><form id="item-remove-form" class="dialog-form"></form></dialog></body></html>`;
}

function removeFormHtml(action, title, description, label, fallbackError, parentId = "") {
  const hiddenParent = parentId
    ? `<input type="hidden" name="parentId" value="${parentId}" />`
    : "";
  return `<form id="item-remove-form" class="dialog-form item-remove-form" method="post" action="${action}" hx-post="${action}" hx-target="#item-remove-form" hx-swap="outerHTML" hx-disabled-elt="#item-remove-form input:not([disabled]), #item-remove-form button:not([disabled])" data-item-remove-form data-fallback-error="${fallbackError}"><header class="dialog-header item-remove-header"><h2 id="item-remove-title">${title}</h2><p id="item-remove-description" class="dialog-help">${description}</p></header>${hiddenParent}<p id="item-remove-error" class="form-error" role="alert" data-item-remove-error hidden></p><footer class="dialog-footer item-remove-footer" aria-live="polite" data-item-remove-footer><button type="button" class="button-secondary" commandfor="item-remove-dialog" command="request-close" autofocus data-item-remove-cancel>Cancel</button><button type="submit" class="button-danger" data-item-remove-submit><span class="submit-label-idle">${label}</span><span class="submit-label-busy" aria-hidden="true">Removing…</span></button></footer></form>`;
}

const sendHtml = (res, html) => res.writeHead(200, { "content-type": "text/html" }).end(html);
const sendRemoved = (res, detail) =>
  res.writeHead(204, { "hx-trigger": JSON.stringify({ "watchlist-item-removed": detail }) }).end();
const readBody = (req) =>
  new Promise((resolve) => {
    let body = "";
    req.on("data", (chunk) => (body += chunk)).on("end", () => resolve(body));
  });

async function withHtmxPage(routes, urlPath, run) {
  const server = http.createServer(async (req, res) => {
    const handler = routes[`${req.method} ${req.url}`];
    return handler ? handler(req, res) : res.writeHead(404).end();
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const browser = await launchPinnedBrowser("chromium");
  const page = await browser.newPage();
  try {
    await page.goto(`http://127.0.0.1:${server.address().port}${urlPath}`);
    await page.addScriptTag({ path: path.join(root, "static/vendor/htmx.min.js") });
    await page.evaluate(
      dialogModules("static/item-edit-fields.js", "static/item-remove-dialog.js"),
    );
    await run(page);
  } finally {
    await page.close();
    await browser.close();
    server.close();
  }
}

const dialogOpen = (page) =>
  page.evaluate(() => document.getElementById("item-remove-dialog").open);
const submit = (page) =>
  page.evaluate(() =>
    document
      .getElementById("item-remove-form")
      .dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })),
  );
const watchlistSettled = (page) =>
  page
    .evaluate(() => {
      window.__watchlistSettled = 0;
      document.addEventListener("htmx:afterSettle", (event) => {
        if (event.detail.target?.matches?.(".watchlist")) window.__watchlistSettled += 1;
      });
    })
    .then(() => page.waitForFunction(() => window.__watchlistSettled > 0));

module.exports = {
  dialogOpen,
  itemRow,
  pageDocument,
  readBody,
  removeFormHtml,
  sendHtml,
  sendRemoved,
  submit,
  watchlistSettled,
  withHtmxPage,
};
