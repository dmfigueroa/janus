const { test } = require("node:test");
const assert = require("node:assert/strict");
const { JSDOM } = require("jsdom");
const fs = require("node:fs");
const http = require("node:http");
const path = require("node:path");

const { patchHtmlDialogElement, patchXPathEvaluate } = require("./jsdom-polyfills.cjs");
const root = path.resolve(__dirname, "..");

function itemRow(id, title, parent) {
  const removeLabel = parent ? "Remove episode" : "Remove item";
  const parentButton = parent
    ? `<button type="button" class="item-action-button" data-item-remove-open="parent" data-item-remove-id="${id}" popovertarget="item-actions-menu-${id}" popovertargetaction="hide" hx-get="/v2/watchlists/41/items/${id}/remove-parent" hx-target="#item-remove-form" hx-select="#item-remove-form" hx-swap="outerHTML" hx-sync="#item-remove-dialog:replace" hx-vals="unset">Remove show</button>`
    : "";
  return `<article data-item-id="${id}"><div class="item-content"><h3>${title}</h3></div><div class="item-controls"><div class="item-actions" data-item-actions="${id}"><button type="button" class="item-actions-trigger" data-item-actions-trigger="${id}" aria-label="More actions for ${title}" popovertarget="item-actions-menu-${id}">...</button><div id="item-actions-menu-${id}" class="item-actions-menu" popover="auto"><button type="button" class="item-action-button" data-item-remove-open="item" data-item-remove-id="${id}" popovertarget="item-actions-menu-${id}" popovertargetaction="hide" hx-get="/v2/watchlists/41/items/${id}/remove" hx-target="#item-remove-form" hx-select="#item-remove-form" hx-swap="outerHTML" hx-sync="#item-remove-dialog:replace" hx-vals="unset">${removeLabel}</button>${parentButton}</div></div></div></article>`;
}

function pageDocument(rowsHtml, query = "") {
  return `<!doctype html><html><head><meta name="htmx-config" content='{"disableInheritance":true}' /></head><body><main class="watchlist"><header class="watchlist-header"><h1 tabindex="-1">Queue</h1></header><form class="watchlist-toolbar"><input id="query" name="query" value="${query}" /></form><div class="timeline">${rowsHtml}</div></main><span id="watchlist-refresh" hidden hx-get="" hx-trigger="watchlist-saved from:body, watchlist-item-saved from:body, watchlist-item-removed from:body" hx-target=".watchlist" hx-select=".watchlist" hx-swap="outerHTML"></span><p id="notification" role="status" hidden></p><p id="request-error" role="alert" hidden>Request failed.</p><dialog id="item-remove-dialog" class="dialog" role="alertdialog" closedby="any" aria-labelledby="item-remove-title" aria-describedby="item-remove-description" data-item-remove-dialog><form id="item-remove-form" class="dialog-form"></form></dialog></body></html>`;
}

function removeFormHtml(action, title, description, label, fallbackError, parentId = "") {
  const hiddenParent = parentId
    ? `<input type="hidden" name="parentId" value="${parentId}" />`
    : "";
  return `<form id="item-remove-form" class="dialog-form item-remove-form" method="post" action="${action}" hx-post="${action}" hx-target="#item-remove-form" hx-swap="outerHTML" hx-disabled-elt="find input, find button" data-item-remove-form data-fallback-error="${fallbackError}"><header class="dialog-header item-remove-header"><h2 id="item-remove-title">${title}</h2><p id="item-remove-description" class="dialog-help">${description}</p></header>${hiddenParent}<p id="item-remove-error" class="form-error" role="alert" data-item-remove-error hidden></p><footer class="dialog-footer item-remove-footer" aria-live="polite" data-item-remove-footer><button type="button" class="button-secondary" commandfor="item-remove-dialog" command="request-close" autofocus data-item-remove-cancel>Cancel</button><button type="submit" class="button-danger" data-item-remove-submit><span class="submit-label-idle">${label}</span><span class="submit-label-busy" aria-hidden="true">Removing…</span></button></footer></form>`;
}

const readStatic = (rel) => fs.readFileSync(path.join(root, rel), "utf8");
const sendHtml = (res, html) => res.writeHead(200, { "content-type": "text/html" }).end(html);
const sendRemoved = (res, detail) =>
  res.writeHead(204, { "hx-trigger": JSON.stringify({ "watchlist-item-removed": detail }) }).end();
const readBody = (req) =>
  new Promise((resolve) => {
    let body = "";
    req.on("data", (chunk) => (body += chunk)).on("end", () => resolve(body));
  });
const submitForm = (win) =>
  win.document
    .getElementById("item-remove-form")
    .dispatchEvent(new win.Event("submit", { bubbles: true, cancelable: true }));
const settled = (doc, match = () => true) =>
  new Promise((resolve) => {
    const listener = (event) => {
      if (!match(event.detail?.target)) return;
      doc.removeEventListener("htmx:afterSettle", listener);
      resolve();
    };
    doc.addEventListener("htmx:afterSettle", listener);
  });

async function withHtmxPage(routes, urlPath, run) {
  const server = http.createServer(async (req, res) => {
    const handler = routes[`${req.method} ${req.url}`];
    return handler ? handler(req, res) : res.writeHead(404).end();
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const dom = await JSDOM.fromURL(`http://127.0.0.1:${server.address().port}${urlPath}`, {
    runScripts: "outside-only",
    pretendToBeVisual: true,
  });
  try {
    patchXPathEvaluate(dom.window);
    patchHtmlDialogElement(dom.window);
    dom.window.eval(readStatic("static/vendor/htmx.min.js"));
    const fields = readStatic("static/item-edit-fields.js").replaceAll(/^export /gm, "");
    const dialog = readStatic("static/item-remove-dialog.js").replace(/^import [\s\S]*?;\n/m, "");
    dom.window.eval(`${fields}\n${dialog}`);
    await new Promise((resolve) => dom.window.setTimeout(resolve, 20));
    await run(dom.window, dom.window.document);
  } finally {
    dom.window.close();
    server.close();
  }
}

const ITEM_FORM = removeFormHtml(
  "/v2/watchlists/41/items/101/remove",
  "Remove episode?",
  "This will remove <strong>Episode 1</strong> from this watchlist.",
  "Remove episode",
  "Failed to remove item",
);
const PARENT_FORM = removeFormHtml(
  "/v2/watchlists/41/items/101/remove-parent",
  "Remove show?",
  "This will remove 2 items from A Show, including 1 watched.",
  "Remove show",
  "Failed to remove group",
  "show-1",
);

test("item removal focuses Cancel, recovers from failed save, retries, and focuses next row", async () => {
  let failOnce = true;
  let removed = false;
  let detailLoads = 0;
  await withHtmxPage(
    {
      "GET /v2/watchlists/41?query=ep": (_req, res) => {
        detailLoads += 1;
        const rows = removed
          ? itemRow(103, "Episode 3", true)
          : `${itemRow(101, "Episode 1", true)}${itemRow(103, "Episode 3", true)}`;
        sendHtml(res, pageDocument(rows, "ep"));
      },
      "GET /v2/watchlists/41/items/101/remove": (_req, res) => sendHtml(res, ITEM_FORM),
      "POST /v2/watchlists/41/items/101/remove": (_req, res) => {
        if (failOnce) {
          failOnce = false;
          return res
            .writeHead(500, { "x-janus-message": "Failed to remove item" })
            .end("Failed to remove item");
        }
        removed = true;
        sendRemoved(res, {
          watchlistId: 41,
          watchlistItemId: 101,
          removedCount: 1,
          message: "Removed item from watchlist.",
        });
      },
    },
    "/v2/watchlists/41?query=ep",
    async (win, doc) => {
      const dialogReady = settled(doc);
      doc.querySelector('[data-item-remove-open="item"][data-item-remove-id="101"]').click();
      const dialog = doc.getElementById("item-remove-dialog");
      await dialogReady;
      assert.equal(dialog.open, true);
      assert.equal(doc.activeElement.hasAttribute("data-item-remove-cancel"), true);

      const failed = new Promise((r) =>
        doc.addEventListener("htmx:responseError", r, { once: true }),
      );
      submitForm(win);
      await failed;
      assert.equal(dialog.open, true);
      assert.equal(
        doc.querySelector("[data-item-remove-error]").textContent,
        "Failed to remove item",
      );
      assert.equal(doc.getElementById("request-error").hidden, true);
      assert.equal(doc.querySelector("[data-item-remove-footer]").hasAttribute("aria-busy"), false);

      const refreshed = settled(doc, (target) => target?.matches?.(".watchlist"));
      submitForm(win);
      await refreshed;
      assert.equal(dialog.open, false);
      assert.equal(doc.querySelector('[data-item-id="101"]'), null);
      assert.equal(doc.getElementById("notification").textContent, "Removed item from watchlist.");
      assert.equal(doc.getElementById("query").value, "ep");
      assert.equal(doc.activeElement.getAttribute("data-item-actions-trigger"), "103");
      assert.ok(detailLoads >= 2);
    },
  );
});

test("parent removal sends parentId, preserves expanded watched run, and blocks cancel while pending", async () => {
  let parentRemoved = false;
  const bodies = [];
  const watchedRun = `<details class="watched-run"><summary>1 watched</summary>${itemRow(105, "Watched Keep", false)}</details>`;
  await withHtmxPage(
    {
      "GET /v2/watchlists/41": (_req, res) =>
        sendHtml(
          res,
          pageDocument(parentRemoved ? watchedRun : `${itemRow(101, "Pilot", true)}${watchedRun}`),
        ),
      "GET /v2/watchlists/41/items/101/remove-parent": (_req, res) => sendHtml(res, PARENT_FORM),
      "POST /v2/watchlists/41/items/101/remove-parent": async (req, res) => {
        bodies.push(await readBody(req));
        parentRemoved = true;
        sendRemoved(res, {
          watchlistId: 41,
          watchlistItemId: 101,
          parentId: "show-1",
          removedCount: 2,
          message: "Removed 2 items from watchlist.",
        });
      },
    },
    "/v2/watchlists/41",
    async (win, doc) => {
      doc.querySelector("details.watched-run").open = true;
      const dialogReady = settled(doc);
      doc.querySelector('[data-item-remove-open="parent"][data-item-remove-id="101"]').click();
      const dialog = doc.getElementById("item-remove-dialog");
      await dialogReady;
      assert.equal(dialog.open, true);

      const form = doc.getElementById("item-remove-form");
      form.classList.add("htmx-request");
      const cancelEvent = new win.Event("cancel", { cancelable: true });
      dialog.dispatchEvent(cancelEvent);
      assert.equal(cancelEvent.defaultPrevented, true);
      form.classList.remove("htmx-request");

      const refreshed = settled(doc, (target) => target?.matches?.(".watchlist"));
      submitForm(win);
      await refreshed;
      assert.equal(dialog.open, false);
      assert.equal(doc.querySelector('[data-item-id="101"]'), null);
      assert.deepEqual(bodies, ["parentId=show-1"]);
      assert.equal(
        doc.getElementById("notification").textContent,
        "Removed 2 items from watchlist.",
      );
      assert.equal(doc.querySelector("details.watched-run").open, true);
      assert.equal(doc.activeElement.getAttribute("data-item-actions-trigger"), "105");
    },
  );
});
