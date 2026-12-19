const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const http = require("node:http");
const path = require("node:path");
const { JSDOM } = require("jsdom");
const { pageEvents, source } = require("./dialog-browser-modules.cjs");
const { patchXPathEvaluate } = require("./jsdom-polyfills.cjs");

const root = path.resolve(__dirname, "..");
const htmxSource = fs.readFileSync(path.join(root, "static/vendor/htmx.min.js"), "utf8");
const markup = `<!doctype html><html><head><meta name="htmx-config" content='{"disableInheritance":true}' /></head><body>
  <div id="watch-now">stale</div>
  <dialog id="edit"></dialog>
  <span id="watch-now-refresh" hidden hx-get="/watch-now" hx-trigger="live-invalidate from:body" hx-target="#watch-now" hx-swap="outerHTML"></span>
</body></html>`;

function pageTransition(window, type, persisted) {
  const event = new window.Event(type);
  Object.defineProperty(event, "persisted", { value: persisted });
  return event;
}

async function waitForHits(hits, count) {
  const deadline = Date.now() + 2000;
  while (hits.length < count) {
    if (Date.now() > deadline) {
      throw new Error(`expected ${count} refresh requests, saw ${hits.length}`);
    }
    await new Promise((resolve) => setTimeout(resolve, 10));
  }
}

async function waitForFresh(window) {
  const deadline = Date.now() + 2000;
  while (window.document.getElementById("watch-now")?.textContent !== "fresh") {
    if (Date.now() > deadline) {
      throw new Error("refresh fragment stayed stale");
    }
    await new Promise((resolve) => setTimeout(resolve, 10));
  }
}

async function start() {
  const hits = [];
  const sources = [];
  const server = http.createServer((request, response) => {
    hits.push({ url: request.url, trigger: request.headers["hx-trigger"] });
    response.writeHead(200, { "content-type": "text/html" }).end('<div id="watch-now">fresh</div>');
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  const dom = new JSDOM(markup, {
    url: `http://127.0.0.1:${port}/`,
    runScripts: "outside-only",
  });
  const { window } = dom;
  patchXPathEvaluate(window);
  let visibility = "visible";
  Object.defineProperty(window.document, "visibilityState", {
    configurable: true,
    get: () => visibility,
  });
  window.EventSource = class EventSource {
    static CLOSED = 2;

    constructor(url) {
      this.url = url;
      this.readyState = 1;
      this.listeners = new Map();
      sources.push(this);
    }

    addEventListener(type, handler) {
      this.listeners.set(type, handler);
    }

    close() {
      this.readyState = 2;
    }

    emit(type, data, id) {
      const event = new window.Event(type);
      event.data = data;
      event.lastEventId = id;
      this.listeners.get(type)?.(event);
    }
  };
  const loaded = new Promise((resolve) => {
    window.document.addEventListener("htmx:load", () => resolve(), { once: true });
  });
  window.eval(htmxSource);
  await loaded;
  window.eval(`${pageEvents()}\n${source("static/live-sync.js")}`);
  return {
    hits,
    sources,
    window,
    setVisibility(next) {
      visibility = next;
    },
    close() {
      server.close();
      window.close();
    },
  };
}

test("an invalidate frame re-gets the fragment and does not insert the event payload", async () => {
  const session = await start();
  try {
    await new Promise((resolve) => setTimeout(resolve, 30));
    assert.equal(session.hits.length, 0);
    assert.equal(session.sources[0].url, "/sync");

    session.sources[0].emit(
      "invalidate",
      JSON.stringify({ id: 4, scopes: [{ kind: "watchlists" }] }),
      "4",
    );
    await waitForHits(session.hits, 1);
    await waitForFresh(session.window);
    assert.equal(session.hits[0].url, "/watch-now");
    assert.equal(session.hits[0].trigger, "watch-now-refresh");
    assert.equal(session.window.document.getElementById("watch-now").textContent, "fresh");
    assert.equal(session.window.document.body.textContent.includes('"kind"'), false);
  } finally {
    session.close();
  }
});

test("a refresh frame, persisted pageshow, visible document, and resume re-get and reconnect", async () => {
  const session = await start();
  try {
    session.sources[0].emit("refresh", '{"full":true}', "4");
    await waitForHits(session.hits, 1);
    await waitForFresh(session.window);
    assert.equal(session.hits[0].trigger, "watch-now-refresh");
    assert.equal(session.window.document.getElementById("watch-now").textContent, "fresh");

    session.window.dispatchEvent(pageTransition(session.window, "pagehide", true));
    assert.equal(session.sources.at(-1).readyState, 2);

    session.window.dispatchEvent(pageTransition(session.window, "pageshow", true));
    await waitForHits(session.hits, 2);
    assert.equal(session.sources.length, 2);
    assert.equal(session.sources.at(-1).url, "/sync?last=4");

    session.setVisibility("hidden");
    session.window.document.dispatchEvent(new session.window.Event("visibilitychange"));
    await new Promise((resolve) => setTimeout(resolve, 40));
    assert.equal(session.hits.length, 2);

    session.setVisibility("visible");
    session.window.document.dispatchEvent(new session.window.Event("visibilitychange"));
    await waitForHits(session.hits, 3);
    assert.equal(session.sources.length, 2);

    session.window.document.dispatchEvent(new session.window.Event("resume"));
    await waitForHits(session.hits, 4);
    assert.equal(session.sources.length, 3);

    session.window.dispatchEvent(pageTransition(session.window, "pageshow", false));
    await new Promise((resolve) => setTimeout(resolve, 40));
    assert.equal(session.hits.length, 4);
    assert.equal(session.sources.at(-1).readyState, 1);
  } finally {
    session.close();
  }
});

test("an open dialog delays the refresh until every dialog is closed", async () => {
  const session = await start();
  try {
    const dialog = session.window.document.querySelector("dialog");
    dialog.setAttribute("open", "");
    session.sources[0].emit("invalidate", '{"id":4,"scopes":[]}', "4");
    await new Promise((resolve) => setTimeout(resolve, 40));
    assert.equal(session.hits.length, 0);
    dialog.removeAttribute("open");
    dialog.dispatchEvent(new session.window.Event("close"));
    await waitForHits(session.hits, 1);
    await waitForFresh(session.window);
    assert.equal(session.window.document.getElementById("watch-now").textContent, "fresh");
  } finally {
    session.close();
  }
});

test("a local POST quiets self-echo before the response and does not flush later", async () => {
  const session = await start();
  try {
    const beforeRequest = new session.window.CustomEvent("htmx:beforeRequest", {
      bubbles: true,
      detail: { requestConfig: { verb: "post" } },
    });
    session.window.document.body.dispatchEvent(beforeRequest);
    session.sources[0].emit("invalidate", '{"id":5,"scopes":[]}', "5");
    await new Promise((resolve) => setTimeout(resolve, 40));
    assert.equal(session.hits.length, 0);

    const afterRequest = new session.window.CustomEvent("htmx:afterRequest", {
      bubbles: true,
      detail: { successful: true, requestConfig: { verb: "post" } },
    });
    session.window.document.body.dispatchEvent(afterRequest);
    session.sources[0].emit("invalidate", '{"id":6,"scopes":[]}', "6");
    await new Promise((resolve) => setTimeout(resolve, 2100));
    assert.equal(session.hits.length, 0);
    assert.equal(session.window.document.getElementById("watch-now").textContent, "stale");
  } finally {
    session.close();
  }
});
