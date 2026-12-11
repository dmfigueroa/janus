const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const http = require("node:http");
const path = require("node:path");
const { JSDOM } = require("jsdom");
const { pageEvents } = require("./dialog-browser-modules.cjs");
const { patchXPathEvaluate } = require("./jsdom-polyfills.cjs");

const root = path.resolve(__dirname, "..");
const htmxSource = fs.readFileSync(path.join(root, "static/vendor/htmx.min.js"), "utf8");

function pageHideEvent(window, persisted) {
  const event = new window.Event("pagehide");
  Object.defineProperty(event, "persisted", { value: persisted });
  return event;
}

function waitForRequest(window) {
  return new Promise((resolve) => {
    window.document.addEventListener("htmx:afterRequest", () => resolve(), { once: true });
  });
}

test("createPageController keeps listeners alive across bfcache pagehide and aborts on real unload", () => {
  const dom = new JSDOM("<!doctype html><html><body><button id='tap'>Tap</button></body></html>", {
    url: "https://janus.example/",
    runScripts: "outside-only",
  });
  const { window } = dom;
  const controller = window.eval(`(() => {\n${pageEvents()}\nreturn createPageController();\n})()`);
  let clicks = 0;
  window.document.getElementById("tap").addEventListener(
    "click",
    () => {
      clicks += 1;
    },
    { signal: controller.signal },
  );

  window.dispatchEvent(pageHideEvent(window, true));
  assert.equal(controller.signal.aborted, false);
  window.document.getElementById("tap").click();
  assert.equal(clicks, 1);

  window.dispatchEvent(pageHideEvent(window, false));
  assert.equal(controller.signal.aborted, true);
  window.document.getElementById("tap").click();
  assert.equal(clicks, 1);

  window.close();
});

test("DOM-guarded lazy HTMX triggers retry after a 500 failure and stop refetching once loaded", async () => {
  const hits = { menu: 0, section: 0 };
  const server = http.createServer((request, response) => {
    if (request.url === "/menu") {
      hits.menu += 1;
      if (hits.menu === 1) return response.writeHead(500).end("fail");
      return response.writeHead(200, { "content-type": "text/html" }).end("<button>Pause</button>");
    }
    if (request.url === "/section") {
      hits.section += 1;
      if (hits.section === 1) return response.writeHead(500).end("fail");
      return response
        .writeHead(200, { "content-type": "text/html" })
        .end("<article>Done</article>");
    }
    response.writeHead(404).end();
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  const markup = `<!doctype html><html><head><meta name="htmx-config" content='{"disableInheritance":true}' /></head><body>
    <button id="menu-btn" type="button" hx-get="/menu" hx-trigger="click[!document.getElementById('card-menu-1')?.childElementCount]" hx-target="#card-menu-1" hx-swap="innerHTML">Menu</button>
    <div id="card-menu-1"></div>
    <details id="sec" hx-get="/section" hx-trigger="toggle[this.open && !!this.querySelector('.section-loading')]" hx-target="#sec-body" hx-swap="innerHTML">
      <summary>Completed</summary>
      <div id="sec-body"><p class="section-loading">Loading…</p></div>
    </details>
  </body></html>`;
  const dom = new JSDOM(markup, { url: `http://127.0.0.1:${port}/`, runScripts: "outside-only" });
  try {
    const { window } = dom;
    patchXPathEvaluate(window);
    const loaded = new Promise((resolve) =>
      window.document.addEventListener("htmx:load", () => resolve(), { once: true }),
    );
    window.eval(htmxSource);
    await loaded;

    const button = window.document.getElementById("menu-btn");
    const firstMenu = waitForRequest(window);
    button.click();
    await firstMenu;
    assert.equal(hits.menu, 1);
    assert.equal(window.document.getElementById("card-menu-1").childElementCount, 0);

    const retryMenu = waitForRequest(window);
    button.click();
    await retryMenu;
    assert.equal(hits.menu, 2);
    assert.equal(window.document.getElementById("card-menu-1").childElementCount, 1);

    button.click();
    await new Promise((resolve) => window.setTimeout(resolve, 30));
    assert.equal(hits.menu, 2);

    const details = window.document.getElementById("sec");
    const firstSection = waitForRequest(window);
    details.open = true;
    await firstSection;
    assert.equal(hits.section, 1);
    assert.ok(window.document.querySelector(".section-loading"));

    details.open = false;
    await new Promise((resolve) => window.setTimeout(resolve, 20));
    const retrySection = waitForRequest(window);
    details.open = true;
    await retrySection;
    assert.equal(hits.section, 2);
    assert.equal(window.document.querySelector(".section-loading"), null);

    details.open = false;
    await new Promise((resolve) => window.setTimeout(resolve, 20));
    details.open = true;
    await new Promise((resolve) => window.setTimeout(resolve, 30));
    assert.equal(hits.section, 2);
  } finally {
    dom.window.close();
    await new Promise((resolve) => server.close(resolve));
  }
});
