const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const http = require("node:http");
const path = require("node:path");
const { JSDOM } = require("jsdom");
const { evalDialogEntry } = require("./dialog-browser-modules.cjs");
const {
  patchCssEscape,
  patchHtmlDialogElement,
  patchXPathEvaluate,
} = require("./jsdom-polyfills.cjs");

const root = path.resolve(__dirname, "..");
const readStatic = (relativePath) => fs.readFileSync(path.join(root, relativePath), "utf8");
const HTMX_CONFIG =
  '{"disableInheritance":true,"responseHandling":[{"code":"204","swap":false},{"code":"[23]..","swap":true},{"code":"[45]..","swap":true,"error":true}]}';

const sendHtml = (response, html) =>
  response.writeHead(200, { "content-type": "text/html" }).end(html);

const lazyWatchedRun = `<details
  class="watched-run"
  data-watched-run-ids="105"
  hx-get="/watchlists/41/watched-run?start=105&amp;query="
  hx-trigger="toggle[this.open && !!this.querySelector('.watched-run-loading')]"
  hx-target="#watched-run-loading-105"
  hx-swap="outerHTML"
  hx-sync="this:replace"
><summary>1 watched item hidden</summary><p id="watched-run-loading-105" class="watched-run-loading" role="status">Loading…</p></details>`;

function detailDocument(bodyHtml) {
  return `<!doctype html><html><head><meta name="htmx-config" content='${HTMX_CONFIG}' /></head><body>
    <main class="watchlist"><div class="timeline">${bodyHtml}</div></main>
    <span id="watchlist-refresh" hidden hx-get="/watchlists/41" hx-trigger="watchlist-item-saved from:body" hx-target=".watchlist" hx-select=".watchlist" hx-swap="outerHTML"></span>
    <p id="request-error" role="alert" hidden></p>
  </body></html>`;
}

async function withServerDom(handler, urlPath, run) {
  const server = http.createServer(handler);
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  const dom = await JSDOM.fromURL(`http://127.0.0.1:${port}${urlPath}`, {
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
    await new Promise((resolve) => server.close(resolve));
  }
}

function nextEvent(document, eventName) {
  return new Promise((resolve) => {
    document.addEventListener(eventName, () => resolve(), { once: true });
  });
}

test("lazy watched run swaps articles as direct children, retries after 500, and stops refetching", async () => {
  let fetches = 0;
  await withServerDom(
    (request, response) => {
      if (request.url === "/watchlists/41") {
        return sendHtml(response, detailDocument(lazyWatchedRun));
      }
      if (request.url === "/watchlists/41/watched-run?start=105&query=") {
        fetches += 1;
        if (fetches === 1) {
          return response.writeHead(500, { "content-type": "text/plain" }).end("fail");
        }
        return sendHtml(
          response,
          '<article data-item-id="105" class="is-watched">Watched</article>',
        );
      }
      response.writeHead(404).end();
    },
    "/watchlists/41",
    async (window, document) => {
      const details = document.querySelector("details.watched-run");
      assert.equal(details.querySelectorAll("article").length, 0);

      const firstAttempt = nextEvent(document, "htmx:afterRequest");
      details.open = true;
      await firstAttempt;
      assert.equal(fetches, 1);
      assert.ok(details.querySelector(".watched-run-loading"));
      assert.equal(details.querySelectorAll("article").length, 0);
      assert.equal(document.getElementById("request-error").hidden, false);

      details.open = false;
      await new Promise((resolve) => window.setTimeout(resolve, 20));
      const retry = nextEvent(document, "htmx:afterSettle");
      details.open = true;
      await retry;
      assert.equal(fetches, 2);
      assert.equal(details.querySelector(".watched-run-loading"), null);
      assert.equal(details.querySelectorAll(":scope > article[data-item-id='105']").length, 1);
      assert.equal(document.getElementById("request-error").hidden, true);

      details.open = false;
      await new Promise((resolve) => window.setTimeout(resolve, 20));
      details.open = true;
      await new Promise((resolve) => window.setTimeout(resolve, 30));
      assert.equal(fetches, 2);
    },
  );
});

test("watchlist refresh restores an expanded lazy watched run and fetches its rows after settle", async () => {
  let watchedRunFetches = 0;
  await withServerDom(
    (request, response) => {
      if (request.url === "/watchlists/41") {
        return sendHtml(response, detailDocument(lazyWatchedRun));
      }
      if (request.url === "/watchlists/41/watched-run?start=105&query=") {
        watchedRunFetches += 1;
        return sendHtml(
          response,
          '<article data-item-id="105" class="is-watched">Watched</article>',
        );
      }
      response.writeHead(404).end();
    },
    "/watchlists/41",
    async (window, document) => {
      const initialLoad = nextEvent(document, "htmx:afterSettle");
      document.querySelector("details.watched-run").open = true;
      await initialLoad;
      assert.equal(watchedRunFetches, 1);
      assert.ok(document.querySelector('details.watched-run > article[data-item-id="105"]'));

      const reloaded = new Promise((resolve) => {
        document.addEventListener("htmx:afterSettle", () => {
          if (document.querySelector('details.watched-run > article[data-item-id="105"]')) {
            resolve();
          }
        });
      });
      document.body.dispatchEvent(new window.CustomEvent("watchlist-item-saved"));
      await reloaded;
      assert.equal(watchedRunFetches, 2);
      assert.equal(document.querySelector("details.watched-run").open, true);
      assert.ok(document.querySelector('details.watched-run > article[data-item-id="105"]'));
    },
  );
});
