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
const root = path.resolve(__dirname, "..");
const readStatic = (rel) => fs.readFileSync(path.join(root, rel), "utf8");

function hxDisabledElt(templateName) {
  const html = fs.readFileSync(path.join(root, "templates", templateName), "utf8");
  const match = html.match(/hx-disabled-elt="([^"]+)"/);
  assert.ok(match, `${templateName} must declare hx-disabled-elt`);
  return match[1];
}

function card(id, name) {
  return `<div class="watchlist-card"><label class="merge-toggle"><input class="merge-toggle-input" type="checkbox" value="${id}" /></label><a class="card-info" href="/watchlists/${id}">${name}</a><button type="button" class="card-menu-trigger">Menu</button></div>`;
}

function browse(cards) {
  return `<div id="watchlist-browse">${cards}</div>`;
}

function page(cards) {
  return `<!doctype html><html><head><meta name="htmx-config" content='{"disableInheritance":true}' /></head><body><main><watchlist-merge><header><h1 data-merge-title>My Lists</h1><button type="button" data-merge-enter>Merge lists</button><button type="button" data-merge-cancel hidden>Cancel</button><button type="button" data-merge-open hidden disabled>Merge</button><p data-merge-totals>2 watchlists, 3 items</p><p data-merge-hint hidden>Select watchlists to merge</p></header><watchlist-browser><form id="watchlist-search" hx-get="/watchlists" hx-target="#watchlist-browse" hx-select="#watchlist-browse" hx-swap="outerHTML" hx-trigger="submit"><input id="query" name="query" /></form>${browse(cards)}</watchlist-browser><dialog id="watchlist-merge-dialog" class="dialog" closedby="any"><form id="watchlist-merge-form" method="get" action="/watchlists/merge" hx-get="/watchlists/merge" hx-target="#watchlist-merge-form" hx-swap="outerHTML"></form></dialog></watchlist-merge></main><span id="watchlist-refresh" hidden hx-get="/watchlists" hx-trigger="watchlist-saved from:body" hx-target="#watchlist-browse" hx-select="#watchlist-browse" hx-swap="outerHTML"></span><div id="notification" role="status" hidden></div></body></html>`;
}

function dialogForm(name = "") {
  return `<form id="watchlist-merge-form" class="dialog-form merge-form" method="post" action="/watchlists/merge" hx-post="/watchlists/merge" hx-target="#watchlist-merge-form" hx-swap="outerHTML" hx-disabled-elt="${hxDisabledElt("watchlist-merge-form.html")}" data-merge-loaded><button type="button" class="dialog-close" aria-label="Close dialog">Close</button><p data-merge-note></p><ol><li data-merge-row data-watchlist-id="41" data-watchlist-name="Alpha"><input type="hidden" name="sourceWatchlistIds" value="41" /><button type="button" data-merge-move="up" aria-label="Move Alpha up" disabled>Up</button><button type="button" data-merge-move="down" aria-label="Move Alpha down">Down</button></li><li data-merge-row data-watchlist-id="42" data-watchlist-name="Beta"><input type="hidden" name="sourceWatchlistIds" value="42" /><button type="button" data-merge-move="up" aria-label="Move Beta up">Up</button><button type="button" data-merge-move="down" aria-label="Move Beta down" disabled>Down</button></li></ol><input type="radio" name="targetMode" value="new" checked /><input id="new-watchlist-name" name="newWatchlistName" value="${name}" /><input type="radio" name="targetMode" value="existing" /><select id="merge-target-watchlist" name="targetWatchlistId"><option value="">Select target watchlist</option><option value="41">Alpha</option><option value="42">Beta</option></select><p data-merge-error role="alert" hidden></p><footer data-merge-footer><button type="button" commandfor="watchlist-merge-dialog" command="request-close">Cancel</button><button type="submit"><span class="submit-label-idle">Merge watchlists</span><span class="submit-label-busy">Merging...</span></button></footer></form>`;
}

const shell = `<form id="watchlist-merge-form" method="get" action="/watchlists/merge" hx-get="/watchlists/merge" hx-target="#watchlist-merge-form" hx-swap="outerHTML"></form><div id="notification" role="status" hx-swap-oob="outerHTML"><span class="notification-message">Watchlists merged successfully</span></div>`;

function settled(doc, match = () => true) {
  return new Promise((resolve) => {
    const listener = (event) => {
      if (!match(event.detail?.target)) return;
      doc.removeEventListener("htmx:afterSettle", listener);
      resolve();
    };
    doc.addEventListener("htmx:afterSettle", listener);
  });
}

async function withPage(handler, run) {
  const server = http.createServer((request, response) => handler(request, response));
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const dom = await JSDOM.fromURL(`http://127.0.0.1:${server.address().port}/watchlists`, {
    runScripts: "outside-only",
    pretendToBeVisual: true,
  });
  try {
    patchXPathEvaluate(dom.window);
    patchHtmlDialogElement(dom.window);
    patchCssEscape(dom.window);
    dom.window.eval(readStatic("static/vendor/htmx.min.js"));
    dom.window.eval(readStatic("static/watchlist-merge.js"));
    await new Promise((resolve) => dom.window.setTimeout(resolve, 20));
    await run(dom.window, dom.window.document);
  } finally {
    dom.window.close();
    server.close();
  }
}

function selectBoth(doc) {
  doc.querySelector("[data-merge-enter]").click();
  doc.querySelector('.merge-toggle-input[value="41"]').click();
  doc.querySelector('.merge-toggle-input[value="42"]').click();
}

test("selection survives a browse swap and the merge control stays disabled under two", async () => {
  await withPage(
    (request, response) => {
      const cards = request.url.includes("query=Alpha")
        ? card(41, "Alpha")
        : `${card(41, "Alpha")}${card(42, "Beta")}`;
      response.writeHead(200, { "content-type": "text/html" }).end(page(cards));
    },
    async (_win, doc) => {
      const merge = doc.querySelector("watchlist-merge");
      doc.querySelector("[data-merge-enter]").click();
      assert.equal(doc.querySelector("[data-merge-title]").textContent, "0 selected");
      assert.equal(doc.querySelector("[data-merge-open]").disabled, true);
      assert.equal(doc.querySelector("[data-merge-hint]").hidden, false);
      doc.querySelector('.merge-toggle-input[value="41"]').click();
      assert.equal(doc.querySelector("[data-merge-open]").disabled, true);
      doc.querySelector('.merge-toggle-input[value="42"]').click();
      assert.equal(doc.querySelector("[data-merge-title]").textContent, "2 selected");
      assert.equal(doc.querySelector("[data-merge-open]").disabled, false);

      const swapped = settled(doc, (target) => target?.id === "watchlist-browse");
      doc.querySelector("#query").value = "Alpha";
      doc.querySelector("#watchlist-search").requestSubmit();
      await swapped;
      assert.equal(doc.querySelector('.merge-toggle-input[value="41"]').checked, true);
      assert.equal(doc.querySelector("[data-merge-title]").textContent, "2 selected");
      assert.equal(merge.hasAttribute("data-selecting"), true);

      doc.querySelector("[data-merge-cancel]").click();
      assert.equal(doc.querySelector("[data-merge-title]").textContent, "My Lists");
      assert.equal(doc.querySelector("[data-merge-enter]").hidden, false);
      assert.equal(merge.hasAttribute("data-selecting"), false);
    },
  );
});

test("dialog reorders, keeps a failed draft, locks pending controls, and reconciles success", async () => {
  let failOnce = true;
  let posted = "";
  let release;
  const gate = new Promise((resolve) => {
    release = resolve;
  });
  await withPage(
    async (request, response) => {
      const url = new URL(request.url, "http://127.0.0.1");
      if (request.method === "GET" && url.pathname === "/watchlists/merge") {
        response.writeHead(200, { "content-type": "text/html" }).end(dialogForm());
        return;
      }
      if (request.method === "POST") {
        posted = await new Promise((resolve) => {
          let body = "";
          request.on("data", (chunk) => (body += chunk)).on("end", () => resolve(body));
        });
        if (failOnce) {
          failOnce = false;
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
      const cards = posted ? card(44, "Queue") : `${card(41, "Alpha")}${card(42, "Beta")}`;
      response.writeHead(200, { "content-type": "text/html" }).end(page(cards));
    },
    async (win, doc) => {
      selectBoth(doc);
      const opened = settled(doc, (target) => target?.id === "watchlist-merge-form");
      doc.querySelector("[data-merge-open]").click();
      await opened;
      const dialog = doc.getElementById("watchlist-merge-dialog");
      assert.equal(dialog.open, true);
      doc.querySelector('[aria-label="Move Alpha down"]').click();
      const rows = [...doc.querySelectorAll("[data-merge-row]")].map(
        (row) => row.dataset.watchlistId,
      );
      assert.deepEqual(rows, ["42", "41"]);
      assert.equal(doc.querySelector('[aria-label="Move Beta up"]').disabled, true);

      doc.querySelector("#watchlist-merge-form").requestSubmit();
      assert.equal(
        doc.querySelector("[data-merge-error]").textContent,
        "Please enter a name for the new watchlist",
      );
      assert.equal(dialog.open, true);

      doc.querySelector("#new-watchlist-name").value = "Queue";
      doc.querySelector('input[value="new"]').checked = false;
      doc.querySelector('input[value="existing"]').checked = true;
      doc.querySelector("#merge-target-watchlist").value = "";
      doc
        .querySelector("#watchlist-merge-form")
        .dispatchEvent(new win.Event("change", { bubbles: true }));
      doc.querySelector("#watchlist-merge-form").requestSubmit();
      assert.equal(
        doc.querySelector("[data-merge-error]").textContent,
        "Please select a target watchlist",
      );

      doc.querySelector('input[value="existing"]').checked = false;
      doc.querySelector('input[value="new"]').checked = true;
      const failed = settled(doc, (target) => target?.id === "watchlist-merge-form");
      doc.querySelector("#watchlist-merge-form").requestSubmit();
      await failed;
      assert.equal(doc.querySelector("#new-watchlist-name").value, "Queue");
      assert.equal(dialog.open, true);
      assert.match(posted, /sourceWatchlistIds=42/);

      const pending = settled(doc);
      doc.querySelector("#watchlist-merge-form").requestSubmit();
      await new Promise((resolve) => win.setTimeout(resolve, 20));
      assert.equal(doc.querySelector("[data-merge-footer]").getAttribute("aria-busy"), "true");
      assert.equal(dialog.getAttribute("closedby"), "none");
      const pendingControls = [
        ...doc.querySelectorAll(
          "#watchlist-merge-form input, #watchlist-merge-form button, #watchlist-merge-form select",
        ),
      ];
      assert.equal(pendingControls.length, 13);
      assert.ok(pendingControls.every((control) => control.disabled));
      release();
      await pending;
      assert.equal(dialog.open, false);
      assert.equal(doc.querySelector("[data-merge-title]").textContent, "My Lists");
      assert.equal(
        doc.getElementById("notification").textContent,
        "Watchlists merged successfully",
      );
    },
  );
});
