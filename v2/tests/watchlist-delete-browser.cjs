const { test } = require("node:test");
const assert = require("node:assert/strict");
const { JSDOM } = require("jsdom");
const fs = require("node:fs");
const http = require("node:http");
const path = require("node:path");

const { patchHtmlDialogElement, patchXPathEvaluate } = require("./jsdom-polyfills.cjs");
const { dialogModules } = require("./dialog-browser-modules.cjs");
const root = path.resolve(__dirname, "..");

function hxDisabledElt(templateName) {
  const html = fs.readFileSync(path.join(root, "templates", templateName), "utf8");
  const match = html.match(/hx-disabled-elt="([^"]+)"/);
  assert.ok(match, `${templateName} must declare hx-disabled-elt`);
  return match[1];
}

const NAME = "Café 東京 <collection>";
const NAME_ATTR = "Café 東京 &lt;collection&gt;";

function pageDocument() {
  return `<!doctype html><html><head><meta name="htmx-config" content='{"disableInheritance":true}' /></head><body><main class="watchlist"><h1>Queue</h1><div class="watchlist-actions" data-watchlist-actions><button type="button" class="watchlist-actions-trigger" data-watchlist-actions-trigger>Menu</button><div id="watchlist-actions-menu" popover="auto"><button type="button" class="watchlist-action-button watchlist-action-danger" data-watchlist-delete-open popovertarget="watchlist-actions-menu" popovertargetaction="hide" hx-get="/watchlists/41/delete?surface=detail" hx-target="#watchlist-delete-form" hx-select="#watchlist-delete-form" hx-swap="outerHTML">Delete watchlist</button></div></div></main><p id="notification" role="status" hidden></p><p id="request-error" role="alert" hidden>Request failed.</p><dialog id="watchlist-delete-dialog" class="dialog" role="alertdialog" closedby="any" aria-labelledby="watchlist-delete-title" aria-describedby="watchlist-delete-description"><form id="watchlist-delete-form" class="dialog-form"></form></dialog></body></html>`;
}

function formHtml() {
  return `<form id="watchlist-delete-form" class="dialog-form watchlist-delete-form" method="post" action="/watchlists/41/delete" hx-post="/watchlists/41/delete" hx-target="#watchlist-delete-form" hx-swap="outerHTML" hx-disabled-elt="${hxDisabledElt("watchlist-delete-form.html")}" data-watchlist-delete-form data-watchlist-name="${NAME_ATTR}" data-fallback-error="Failed to delete watchlist. Please try again."><header class="dialog-header"><h2 id="watchlist-delete-title">Delete watchlist?</h2><p id="watchlist-delete-description">This permanently deletes this watchlist and all its items. This cannot be undone.</p></header><input type="hidden" name="surface" value="detail" /><div class="delete-name-box"><p class="delete-name">${NAME_ATTR}</p><button type="button" class="delete-copy-button" aria-label="Copy watchlist name" data-watchlist-delete-copy>Copy</button></div><p class="delete-copy-status" role="status" data-watchlist-delete-copy-status></p><label for="watchlist-delete-confirm">Type the watchlist name to confirm</label><input id="watchlist-delete-confirm" type="text" autofocus data-watchlist-delete-confirm /><p class="form-error" role="alert" data-watchlist-delete-error hidden></p><footer class="dialog-footer" data-watchlist-delete-footer><button type="button" class="button-secondary" commandfor="watchlist-delete-dialog" command="request-close" data-watchlist-delete-cancel>Cancel</button><button type="submit" class="button-danger" data-watchlist-delete-submit disabled><span class="submit-label-idle">Delete watchlist</span><span class="submit-label-busy">Deleting…</span></button></footer></form>`;
}

const readStatic = (rel) => fs.readFileSync(path.join(root, rel), "utf8");
const settled = (doc) =>
  new Promise((resolve) => {
    doc.addEventListener("htmx:afterSettle", () => resolve(), { once: true });
  });

function installCommand(win, doc) {
  doc.addEventListener("click", (event) => {
    const button =
      event.target instanceof win.Element
        ? event.target.closest("[command='request-close']")
        : null;
    if (!button) return;
    doc.getElementById(button.getAttribute("commandfor"))?.requestClose();
  });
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
  const dom = await JSDOM.fromURL(`http://127.0.0.1:${server.address().port}/watchlists/41`, {
    runScripts: "outside-only",
    pretendToBeVisual: true,
  });
  try {
    patchXPathEvaluate(dom.window);
    patchHtmlDialogElement(dom.window);
    installCommand(dom.window, dom.window.document);
    dom.window.eval(readStatic("static/vendor/htmx.min.js"));
    dom.window.eval(
      dialogModules("static/item-edit-fields.js", "static/watchlist-delete-dialog.js"),
    );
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

test("delete stays disabled until the trimmed name matches, then reports copy success and failure", async () => {
  let copyResult = Promise.resolve();
  await withPage(
    {
      "GET /watchlists/41/delete?surface=detail": (_req, res) =>
        res.writeHead(200, { "content-type": "text/html" }).end(formHtml()),
    },
    async (win, doc) => {
      win.navigator.clipboard = {
        writeText: () => copyResult,
      };
      const dialog = await openDialog(doc);
      const input = doc.getElementById("watchlist-delete-confirm");
      const submit = doc.querySelector("[data-watchlist-delete-submit]");
      assert.equal(dialog.open, true);
      assert.equal(submit.disabled, true);
      assert.equal(doc.activeElement, input);

      input.value = `  ${NAME}  `;
      input.dispatchEvent(new win.Event("input", { bubbles: true }));
      assert.equal(submit.disabled, false);
      input.value = `${NAME}x`;
      input.dispatchEvent(new win.Event("input", { bubbles: true }));
      assert.equal(submit.disabled, true);
      input.value = NAME;
      input.dispatchEvent(new win.Event("input", { bubbles: true }));
      assert.equal(submit.disabled, false);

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

test("cancel returns focus to the opener and a pending request blocks close", async () => {
  await withPage(
    {
      "GET /watchlists/41/delete?surface=detail": (_req, res) =>
        res.writeHead(200, { "content-type": "text/html" }).end(formHtml()),
    },
    async (win, doc) => {
      const opener = doc.querySelector("[data-watchlist-delete-open]");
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
      assert.equal(doc.activeElement, opener);
    },
  );
});

test("the footer is busy while the request runs and shows the server error inline", async () => {
  await withPage(
    {
      "GET /watchlists/41/delete?surface=detail": (_req, res) =>
        res.writeHead(200, { "content-type": "text/html" }).end(formHtml()),
      "POST /watchlists/41/delete": (_req, res) =>
        res
          .writeHead(500, { "x-janus-message": "Failed to delete watchlist. Please try again." })
          .end("Failed to delete watchlist. Please try again."),
    },
    async (win, doc) => {
      const dialog = await openDialog(doc);
      const form = doc.getElementById("watchlist-delete-form");
      const input = doc.getElementById("watchlist-delete-confirm");
      input.value = NAME;
      input.dispatchEvent(new win.Event("input", { bubbles: true }));
      const failed = new Promise((resolve) =>
        doc.addEventListener("htmx:responseError", resolve, { once: true }),
      );
      const started = new Promise((resolve) => {
        doc.addEventListener(
          "htmx:beforeRequest",
          () =>
            resolve(form.querySelector("[data-watchlist-delete-footer]").getAttribute("aria-busy")),
          { once: true },
        );
      });
      form.dispatchEvent(new win.Event("submit", { bubbles: true, cancelable: true }));
      assert.equal(await started, "true");
      const pendingControls = [...form.querySelectorAll("input, button, select, textarea")];
      assert.equal(pendingControls.length, 5);
      assert.ok(pendingControls.every((control) => control.disabled));
      await failed;
      assert.equal(dialog.open, true);
      assert.equal(
        form.querySelector("[data-watchlist-delete-footer]").hasAttribute("aria-busy"),
        false,
      );
      assert.equal(
        doc.querySelector("[data-watchlist-delete-error]").textContent,
        "Failed to delete watchlist. Please try again.",
      );
      assert.equal(doc.getElementById("request-error").hidden, true);
      assert.equal(form.querySelector(".submit-label-busy").textContent, "Deleting…");
    },
  );
});
