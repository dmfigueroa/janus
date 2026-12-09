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

const HTMX_CONFIG =
  '{"disableInheritance":true,"responseHandling":[{"code":"204","swap":false},{"code":"[23]..","swap":true},{"code":"[45]..","swap":true,"error":true}]}';
const NAME = "Café 東京 <collection>";
const NAME_ATTR = "Café 東京 &lt;collection&gt;";
const NAME_PATTERN = String.raw`\s*Café 東京 <collection>\s*`;

function hxDisabledElt(templateName) {
  const html = fs.readFileSync(path.join(root, "templates", templateName), "utf8");
  const match = html.match(/hx-disabled-elt="([^"]+)"/);
  assert.ok(match, `${templateName} must declare hx-disabled-elt`);
  return match[1];
}

function pageDocument() {
  return `<!doctype html><html><head><meta name="htmx-config" content='${HTMX_CONFIG}' /></head><body><main class="watchlist"><h1>Queue</h1><div class="watchlist-actions" data-watchlist-actions><button type="button" class="watchlist-actions-trigger" data-watchlist-actions-trigger>Menu</button><div id="watchlist-actions-menu" popover="auto"><button type="button" class="watchlist-action-button watchlist-action-danger" commandfor="watchlist-delete-dialog" command="show-modal" data-watchlist-delete-open popovertarget="watchlist-actions-menu" popovertargetaction="hide" hx-get="/watchlists/41/delete?surface=detail" hx-target="#watchlist-delete-form" hx-select="#watchlist-delete-form" hx-swap="outerHTML">Delete watchlist</button></div></div></main><p id="notification" role="status" hidden></p><p id="request-error" role="alert" hidden>Request failed.</p><dialog id="watchlist-delete-dialog" class="dialog" role="alertdialog" closedby="any" aria-labelledby="watchlist-delete-title" aria-describedby="watchlist-delete-description"><form id="watchlist-delete-form" class="dialog-form"></form></dialog></body></html>`;
}

function formHtml() {
  return `<form id="watchlist-delete-form" class="dialog-form watchlist-delete-form" method="post" action="/watchlists/41/delete" hx-post="/watchlists/41/delete" hx-target="#watchlist-delete-form" hx-swap="outerHTML" hx-disabled-elt="${hxDisabledElt("watchlist-delete-form.html")}" data-watchlist-delete-form data-watchlist-name="${NAME_ATTR}"><header class="dialog-header"><h2 id="watchlist-delete-title">Delete watchlist?</h2><p id="watchlist-delete-description">This permanently deletes this watchlist.</p></header><input type="hidden" name="surface" value="detail" /><div class="delete-name-box"><p class="delete-name">${NAME_ATTR}</p><button type="button" class="delete-copy-button" aria-label="Copy watchlist name" data-watchlist-delete-copy data-copy-text="${NAME_ATTR}" data-copy-status="#watchlist-delete-copy-status">Copy</button></div><p id="watchlist-delete-copy-status" class="delete-copy-status" role="status" data-watchlist-delete-copy-status></p><label for="watchlist-delete-confirm">Type the watchlist name to confirm</label><input id="watchlist-delete-confirm" type="text" required pattern="${NAME_PATTERN}" autofocus data-watchlist-delete-confirm /><p id="watchlist-delete-error" class="form-error" role="alert" data-watchlist-delete-error hidden></p><footer class="dialog-footer" data-watchlist-delete-footer><button type="button" class="button-secondary" commandfor="watchlist-delete-dialog" command="request-close" data-watchlist-delete-cancel>Cancel</button><button type="submit" class="button-danger" data-watchlist-delete-submit><span class="submit-label-idle">Delete watchlist</span><span class="submit-label-busy">Deleting…</span></button></footer></form>`;
}

const readStatic = (rel) => fs.readFileSync(path.join(root, rel), "utf8");
const settled = (doc) =>
  new Promise((resolve) => {
    doc.addEventListener("htmx:afterSettle", () => resolve(), { once: true });
  });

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
  const dom = await JSDOM.fromURL(`http://127.0.0.1:${server.address().port}/watchlists/41`, {
    runScripts: "outside-only",
    pretendToBeVisual: true,
  });
  try {
    patchCssEscape(dom.window);
    patchXPathEvaluate(dom.window);
    patchHtmlDialogElement(dom.window);
    dom.window.eval(readStatic("static/vendor/htmx.min.js"));
    evalDialogEntry(dom.window);
    await new Promise((resolve) => dom.window.setTimeout(resolve, 20));
    await run(dom.window, dom.window.document);
  } finally {
    dom.window.close();
    server.close();
  }
}

async function openDialog(doc) {
  const ready = settled(doc);
  doc.querySelector("[data-watchlist-delete-open]").click();
  await ready;
  return doc.getElementById("watchlist-delete-dialog");
}

test("delete uses native pattern validation and reports copy success and failure", async () => {
  let copyResult = Promise.resolve();
  await withPage(
    {
      "GET /watchlists/41/delete?surface=detail": (_req, res) =>
        res.writeHead(200, { "content-type": "text/html" }).end(formHtml()),
    },
    async (win, doc) => {
      win.navigator.clipboard = { writeText: () => copyResult };
      const dialog = await openDialog(doc);
      const input = doc.getElementById("watchlist-delete-confirm");
      assert.equal(dialog.open, true);
      assert.equal(input.checkValidity(), false);
      assert.equal(doc.activeElement, input);

      input.value = `  ${NAME}  `;
      assert.equal(input.checkValidity(), true);
      input.value = `${NAME}x`;
      assert.equal(input.checkValidity(), false);
      input.value = NAME;
      assert.equal(input.checkValidity(), true);

      doc.querySelector("[data-watchlist-delete-copy]").click();
      await new Promise((resolve) => win.setTimeout(resolve, 0));
      assert.equal(
        doc.querySelector("[data-watchlist-delete-copy-status]").textContent,
        "Watchlist name copied",
      );

      copyResult = Promise.reject(new Error("denied"));
      doc.querySelector("[data-watchlist-delete-copy]").click();
      await new Promise((resolve) => win.setTimeout(resolve, 0));
      assert.equal(
        doc.querySelector("[data-watchlist-delete-copy-status]").textContent,
        "Could not copy the watchlist name. Please select and copy it manually.",
      );
    },
  );
});

test("cancel returns focus to the menu trigger and a pending request blocks close", async () => {
  await withPage(
    {
      "GET /watchlists/41/delete?surface=detail": (_req, res) =>
        res.writeHead(200, { "content-type": "text/html" }).end(formHtml()),
    },
    async (win, doc) => {
      const trigger = doc.querySelector("[data-watchlist-actions-trigger]");
      const dialog = await openDialog(doc);
      const form = doc.getElementById("watchlist-delete-form");
      form.classList.add("htmx-request");
      const blocked = new win.Event("cancel", { cancelable: true });
      dialog.dispatchEvent(blocked);
      assert.equal(blocked.defaultPrevented, true);
      assert.equal(dialog.open, true);
      form.classList.remove("htmx-request");

      doc.querySelector("[data-watchlist-delete-cancel]").click();
      assert.equal(dialog.open, false);
      assert.equal(doc.activeElement, trigger);
    },
  );
});

test("htmx disables controls while pending and swaps OOB inline server error without global banner", async () => {
  await withPage(
    {
      "GET /watchlists/41/delete?surface=detail": (_req, res) =>
        res.writeHead(200, { "content-type": "text/html" }).end(formHtml()),
      "POST /watchlists/41/delete": (_req, res) =>
        res
          .writeHead(500, {
            "content-type": "text/html",
            "hx-reswap": "none",
            "x-janus-message": "Failed to delete watchlist. Please try again.",
          })
          .end(
            '<p id="watchlist-delete-error" class="form-error" role="alert" data-watchlist-delete-error hx-swap-oob="outerHTML">Failed to delete watchlist. Please try again.</p>',
          ),
    },
    async (win, doc) => {
      const dialog = await openDialog(doc);
      const form = doc.getElementById("watchlist-delete-form");
      doc.getElementById("watchlist-delete-confirm").value = NAME;
      const done = new Promise((resolve) =>
        doc.addEventListener("htmx:afterRequest", resolve, { once: true }),
      );
      form.dispatchEvent(new win.Event("submit", { bubbles: true, cancelable: true }));
      const pendingControls = [...form.querySelectorAll("input, button")];
      assert.ok(pendingControls.every((control) => control.disabled));
      await done;
      assert.equal(dialog.open, true);
      assert.equal(
        doc.querySelector("[data-watchlist-delete-error]").textContent,
        "Failed to delete watchlist. Please try again.",
      );
      assert.equal(doc.getElementById("request-error").hidden, true);
    },
  );
});
