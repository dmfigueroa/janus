const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const http = require("node:http");
const path = require("node:path");
const { JSDOM } = require("jsdom");
const { patchXPathEvaluate } = require("./jsdom-polyfills.cjs");

const root = path.resolve(__dirname, "..");
const htmxSource = fs.readFileSync(path.join(root, "static/vendor/htmx.min.js"), "utf8");
const syncAttribute = 'hx-sync="#list-requests:queue all"';

function button(id, url, synced) {
  const sync = synced ? ` ${syncAttribute}` : "";
  return `<button id="${id}" hx-post="${url}" hx-target="#list" hx-swap="outerHTML"${sync}>${id}</button>`;
}

function page({ synced, outside = false }) {
  const trailing = outside ? button("outside", "/outside", synced) : "";
  const list = `${button("first", "/first", synced)}${button("second", "/second", synced)}`;
  return `<!doctype html><html><head><meta name="htmx-config" content='{"disableInheritance":true}' /></head><body><div id="list-requests"><div id="list">${list}</div>${trailing}</div></body></html>`;
}

function hold(gates, url) {
  let release = () => {};
  const gate = new Promise((resolve) => {
    release = resolve;
  });
  gates.set(url, gate);
  return release;
}

async function waitFor(predicate) {
  const deadline = Date.now() + 1000;
  while (!predicate()) {
    if (Date.now() > deadline) return false;
    await new Promise((resolve) => setTimeout(resolve, 10));
  }
  return true;
}

async function open(markup) {
  const gates = new Map();
  const seen = [];
  const connectedSwaps = [];
  const server = http.createServer(async (request, response) => {
    seen.push(request.url);
    const gate = gates.get(request.url);
    if (gate) await gate;
    response.writeHead(200, { "content-type": "text/html" });
    response.end(`<div id="list" data-gen="${request.url}">${request.url}</div>`);
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  const dom = new JSDOM(markup, {
    url: `http://127.0.0.1:${port}/`,
    runScripts: "outside-only",
  });
  patchXPathEvaluate(dom.window);
  dom.window.document.addEventListener("htmx:beforeSwap", (event) => {
    connectedSwaps.push(event.detail.target?.isConnected === true);
  });
  dom.window.eval(htmxSource);
  return {
    dom,
    seen,
    gates,
    connectedSwaps,
    close: async () => {
      dom.window.close();
      await new Promise((resolve) => server.close(resolve));
    },
  };
}

function liveGen(window) {
  return window.document.getElementById("list")?.dataset.gen ?? "";
}

async function click(window, id) {
  window.document.getElementById(id).click();
  await new Promise((resolve) => window.setTimeout(resolve, 20));
}

test("overlapping list swaps without hx-sync apply the slower response to a detached list", async () => {
  const session = await open(page({ synced: false }));
  const release = hold(session.gates, "/first");
  try {
    await click(session.dom.window, "first");
    assert.equal(await waitFor(() => session.seen.includes("/first")), true);
    const original = session.dom.window.document.getElementById("list");
    await click(session.dom.window, "second");
    assert.equal(await waitFor(() => liveGen(session.dom.window) === "/second"), true);
    assert.equal(original.isConnected, false);
    release();
    await new Promise((resolve) => setTimeout(resolve, 150));
    assert.equal(original.isConnected, false);
    assert.equal(liveGen(session.dom.window), "/second");
    assert.deepEqual(session.seen, ["/first", "/second"]);
  } finally {
    release();
    await session.close();
  }
});

test("hx-sync on the stable host drops the detached second click and keeps the live list", async () => {
  const session = await open(page({ synced: true }));
  const release = hold(session.gates, "/first");
  try {
    await click(session.dom.window, "first");
    assert.equal(await waitFor(() => session.seen.includes("/first")), true);
    await click(session.dom.window, "second");
    assert.deepEqual(session.seen, ["/first"]);
    release();
    assert.equal(await waitFor(() => liveGen(session.dom.window) === "/first"), true);
    await new Promise((resolve) => setTimeout(resolve, 80));
    assert.deepEqual(session.seen, ["/first"]);
    assert.equal(session.connectedSwaps.every(Boolean), true);
  } finally {
    release();
    await session.close();
  }
});

test("a trigger outside the list queues on the same host and then updates the live list", async () => {
  const session = await open(page({ synced: true, outside: true }));
  const release = hold(session.gates, "/first");
  try {
    await click(session.dom.window, "first");
    assert.equal(await waitFor(() => session.seen.includes("/first")), true);
    await click(session.dom.window, "outside");
    assert.deepEqual(session.seen, ["/first"]);
    release();
    assert.equal(await waitFor(() => liveGen(session.dom.window) === "/outside"), true);
    assert.deepEqual(session.seen, ["/first", "/outside"]);
    assert.equal(session.connectedSwaps.every(Boolean), true);
  } finally {
    release();
    await session.close();
  }
});

test("card, undo, search, refresh, and pagination share #list-requests", () => {
  const read = (name) => fs.readFileSync(path.join(root, "templates", name), "utf8");
  assert.equal(
    (read("watchlist-card.html").match(/hx-sync="#list-requests:queue all"/g) ?? []).length,
    5,
  );
  for (const name of [
    "notification-oob.html",
    "watchlists.html",
    "watchlist-browse.html",
    "watch-now.html",
    "lineup-detail.html",
  ]) {
    assert.match(read(name), /hx-sync="#list-requests:queue all"/);
  }
  for (const name of ["watchlists.html", "watch-now.html", "lineup-detail.html"]) {
    assert.match(read(name), /id="list-requests"/);
  }
});
