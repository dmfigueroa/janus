const { test } = require("node:test");
const assert = require("node:assert/strict");
const { JSDOM } = require("jsdom");
const fs = require("node:fs");
const path = require("node:path");
const {
  patchCssEscape,
  patchHtmlDialogElement,
  patchXPathEvaluate,
} = require("./jsdom-polyfills.cjs");
const {
  installReorderModules,
  page,
  stubClientRects,
  timeline,
  whenReorderSettled,
} = require("./reorder-browser-fixtures.cjs");
const root = path.resolve(__dirname, "..");

function whenHtmxLoaded(window) {
  return new Promise((resolve) => {
    window.document.addEventListener("htmx:load", () => resolve(), { once: true });
  });
}

async function verifyReorder({ failPost, methods, status }) {
  const http = require("node:http");
  const requests = [];
  const server = http.createServer((request, response) => {
    let body = "";
    request.on("data", (chunk) => {
      body += chunk;
    });
    request.on("end", () => {
      requests.push({ method: request.method, headers: request.headers, body });
      if (failPost && request.method === "POST") {
        response.writeHead(500);
        response.end("Failed to save");
        return;
      }
      response.writeHead(200, { "Content-Type": "text/html" });
      response.end(page([2, 1]).replace('role="status"></p>', 'role="status">Order saved.</p>'));
    });
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const dom = new JSDOM(`${page([1, 2])}<p id="request-error" role="alert" hidden></p>`, {
    url: `http://127.0.0.1:${server.address().port}/v2/watchlists/41?query=first`,
    runScripts: "outside-only",
  });
  try {
    const { window } = dom;
    window.scrollTo = () => {};
    stubClientRects(window);
    patchXPathEvaluate(window);
    const htmxReady = whenHtmxLoaded(window);
    window.eval(fs.readFileSync(path.join(root, "static/vendor/htmx.min.js"), "utf8"));
    window.eval(fs.readFileSync(path.join(root, "static/vendor/Sortable.min.js"), "utf8"));
    window.eval(fs.readFileSync(path.join(root, "static/app.js"), "utf8"));
    installReorderModules(window);
    await htmxReady;
    const settled = whenReorderSettled(window, status);
    window.document
      .querySelector("button")
      .dispatchEvent(
        new window.KeyboardEvent("keydown", { key: "ArrowDown", altKey: true, bubbles: true }),
      );
    await settled;
    assert.deepEqual(
      requests.map((request) => request.method),
      methods,
    );
    assert.equal(requests[0].headers["hx-request"], "true");
    assert.match(requests[0].headers["content-type"], /application\/x-www-form-urlencoded/);
    assert.equal(new URLSearchParams(requests[0].body).get("movedItemId"), "1");
    assert.equal(window.document.querySelector("article").dataset.itemId, "2");
    assert.equal(window.document.getElementById("reorder-status").textContent, status);
    assert.equal(window.document.activeElement.closest("article").dataset.itemId, "1");
    assert.equal(window.document.querySelector(".timeline").hasAttribute("aria-busy"), false);
    assert.equal(window.document.getElementById("request-error").hidden, true);
  } finally {
    dom.window.close();
    await new Promise((resolve) => server.close(resolve));
  }
}

test("real HTMX uses hx-post and swaps server HTML without a follow-up GET", () =>
  verifyReorder({ failPost: false, methods: ["POST"], status: "Order saved." }));
test("real HTMX uses hx-get to recover from a failed save", () =>
  verifyReorder({
    failPost: true,
    methods: ["POST", "GET"],
    status: "Current order restored. Check the order before trying again.",
  }));

function detailPageHtml(mode) {
  const modes = {
    release: {
      timelineHtml: '<div class="timeline"><h2>2020</h2><article data-item-id="1"></article></div>',
      releaseChecked: "checked",
      customChecked: "",
    },
    custom: {
      timelineHtml: timeline([1, 2]),
      releaseChecked: "",
      customChecked: "checked",
    },
  };
  const { timelineHtml, releaseChecked, customChecked } = modes[mode];
  return `<main class="watchlist">
      <div class="watchlist-actions" data-watchlist-actions>
        <button type="button" class="watchlist-actions-trigger" data-watchlist-actions-trigger aria-label="Watchlist actions">More</button>
        <div id="watchlist-actions-menu" class="watchlist-actions-menu" popover="auto">
          <button type="button" class="watchlist-action-button" data-watchlist-dialog-open="edit" data-watchlist-dialog-trigger="header">Edit watchlist</button>
        </div>
      </div>
      ${timelineHtml}
    </main>
    <span id="watchlist-refresh" hidden hx-get="" hx-trigger="watchlist-saved from:body" hx-target=".watchlist" hx-select=".watchlist" hx-select-oob="#watchlist-form" hx-swap="outerHTML"></span>
    <p id="notification" role="status" hidden></p>
    <watchlist-dialog>
      <dialog id="watchlist-dialog">
        <form id="watchlist-form">
          <input id="watchlist-name" name="name" value="MCU" />
          <input type="radio" name="itemOrderMode" value="release" ${releaseChecked} />
          <input type="radio" name="itemOrderMode" value="custom" ${customChecked} />
        </form>
      </dialog>
    </watchlist-dialog>`;
}

test("real HTMX detail refresh updates timeline and edit dialog defaults via OOB swap", async () => {
  const http = require("node:http");
  const server = http.createServer((_, response) => {
    response.writeHead(200, { "Content-Type": "text/html" });
    response.end(detailPageHtml("custom"));
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const dom = new JSDOM(detailPageHtml("release"), {
    url: `http://127.0.0.1:${server.address().port}/v2/watchlists/41?unwatched=false`,
    runScripts: "outside-only",
  });
  try {
    const { window } = dom;
    patchCssEscape(window);
    patchXPathEvaluate(window);
    patchHtmlDialogElement(window);
    const htmxReady = whenHtmxLoaded(window);
    window.eval(fs.readFileSync(path.join(root, "static/vendor/htmx.min.js"), "utf8"));
    window.eval(fs.readFileSync(path.join(root, "static/watchlist-dialog.js"), "utf8"));
    await htmxReady;
    const menuItem = window.document.querySelector('[data-watchlist-dialog-open="edit"]');
    menuItem.focus();
    menuItem.dispatchEvent(new window.MouseEvent("click", { bubbles: true, cancelable: true }));
    const settled = new Promise((resolve) =>
      window.document.addEventListener("htmx:afterSettle", resolve, { once: true }),
    );
    window.document.body.dispatchEvent(
      new window.CustomEvent("watchlist-saved", {
        bubbles: true,
        detail: { mode: "edit", message: "Changes saved successfully" },
      }),
    );
    await settled;
    assert.ok(window.document.querySelector("watchlist-reorder"));
    assert.equal(window.document.getElementById("watchlist-dialog").open, false);
    assert.ok(window.document.activeElement?.hasAttribute("data-watchlist-actions-trigger"));
    window.document
      .querySelector('[data-watchlist-dialog-open="edit"]')
      .dispatchEvent(new window.MouseEvent("click", { bubbles: true, cancelable: true }));
    assert.equal(window.document.querySelector('input[value="custom"]').checked, true);
    assert.equal(window.document.querySelector('input[value="release"]').checked, false);
  } finally {
    dom.window.close();
    await new Promise((resolve) => server.close(resolve));
  }
});
