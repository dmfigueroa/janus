const { test } = require("node:test");
const assert = require("node:assert/strict");
const { JSDOM } = require("jsdom");
const fs = require("node:fs");
const http = require("node:http");
const path = require("node:path");
const { patchCssEscape, patchXPathEvaluate } = require("./jsdom-polyfills.cjs");
const {
  installReorderModules,
  openReorderPage,
  page,
  whenStatus,
} = require("./reorder-browser-fixtures.cjs");
const root = path.resolve(__dirname, "..");

function emit(window, target, type, detail) {
  const event = new window.CustomEvent(type, { bubbles: true, cancelable: true, detail });
  target.dispatchEvent(event);
  return event;
}

function triggerMoveDown(window) {
  window.document
    .querySelector("button")
    .dispatchEvent(
      new window.KeyboardEvent("keydown", { key: "ArrowDown", altKey: true, bubbles: true }),
    );
}

test("failed reconciliation locks reorder without blocking future swaps and recovers on swap", async () => {
  const { dom, window } = openReorderPage(
    `${page([1, 2])}<p id="request-error" role="alert" hidden></p>`,
    () => ({ ok: false }),
  );
  const timeline = window.document.querySelector("watchlist-reorder");
  const failed = whenStatus(window, /Refresh before reordering again/);
  triggerMoveDown(window);
  await failed;
  emit(window, timeline, "htmx:responseError", {
    elt: timeline,
    xhr: { getResponseHeader: () => null },
  });

  assert.equal(timeline.hasAttribute("aria-busy"), false);
  assert.equal(window.document.getElementById("request-error").hidden, true);
  assert.equal(
    emit(window, window.document, "htmx:beforeSwap", { target: timeline }).defaultPrevented,
    false,
  );

  emit(window, timeline, "htmx:afterSwap", { target: timeline });
  assert.equal(timeline.phase, "idle");
  dom.window.close();
});

test("disconnectedCallback resets phase, clears hx-vals, and aborts recovery listeners", async () => {
  let resolveRecovery;
  let calls = 0;
  const { dom, window } = openReorderPage(page([1, 2]), () => {
    calls += 1;
    if (calls === 1) return { ok: false };
    return new Promise((resolve) => {
      resolveRecovery = () => resolve({ ok: true, text: async () => page([1, 2]) });
    });
  });
  const timeline = window.document.querySelector("watchlist-reorder");
  const reconciling = whenStatus(window, /Restoring current order/);
  triggerMoveDown(window);
  await reconciling;

  timeline.setAttribute("hx-vals", '{"stale":true}');
  timeline.remove();
  assert.equal(timeline.hasAttribute("hx-vals"), false);
  assert.equal(timeline.hasAttribute("aria-busy"), false);
  assert.equal(timeline.phase, "idle");

  resolveRecovery?.();
  await new Promise((resolve) => setTimeout(resolve, 20));
  assert.equal(window.document.getElementById("reorder-recovery").hasAttribute("hx-vals"), false);
  dom.window.close();
});

test("request correlates xhr, ignores child htmx:afterRequest, and strips hx-vals", async () => {
  const dom = new JSDOM(page([1, 2]), {
    url: "https://janus.example/v2/watchlists/41?query=first",
    runScripts: "outside-only",
  });
  const { window } = dom;
  window.scrollTo = () => {};
  window.eval(fs.readFileSync(path.join(root, "static/vendor/Sortable.min.js"), "utf8"));
  installReorderModules(window);
  const timeline = window.document.querySelector("watchlist-reorder");
  const child = timeline.querySelector("button");
  const ownXhr = { id: "own" };
  const wrongXhr = { id: "wrong" };

  timeline.addEventListener("reorder", () => {
    emit(window, timeline, "htmx:beforeRequest", { elt: timeline, xhr: ownXhr });
  });

  const pending = timeline.request(timeline, "reorder", { movedItemId: "1" });
  let settled = false;
  pending.then(() => {
    settled = true;
  });

  emit(window, child, "htmx:afterRequest", { elt: child, xhr: wrongXhr, successful: true });
  emit(window, timeline, "htmx:afterRequest", { elt: timeline, xhr: wrongXhr, successful: true });
  await Promise.resolve();
  assert.equal(settled, false);

  emit(window, timeline, "htmx:afterRequest", { elt: timeline, xhr: ownXhr, successful: true });
  await pending;
  assert.equal(settled, true);
  assert.equal(timeline.hasAttribute("hx-vals"), false);
  dom.window.close();
});

test("visible skips rows inside collapsed details without calling getClientRects", () => {
  const dom = new JSDOM(
    '<watchlist-reorder class="timeline"><article data-item-id="1"></article><details><summary>Watched</summary><article data-item-id="2"></article></details><details open><summary>Open</summary><article data-item-id="3"></article></details></watchlist-reorder>',
    { url: "https://janus.example/v2/watchlists/41", runScripts: "outside-only" },
  );
  const { window } = dom;
  let rectCalls = 0;
  window.HTMLElement.prototype.getClientRects = () => {
    rectCalls += 1;
    return [1];
  };
  window.eval(fs.readFileSync(path.join(root, "static/vendor/Sortable.min.js"), "utf8"));
  installReorderModules(window);
  const timeline = window.document.querySelector("watchlist-reorder");
  assert.deepEqual(
    Array.from(timeline.visible(), (row) => row.dataset.itemId),
    ["1", "3"],
  );
  assert.equal(rectCalls, 0);
  dom.window.close();
});

test("real HTMX home refresh inside watchlist-browser updates #home-totals via OOB swap", async () => {
  const server = http.createServer((_, response) => {
    response.writeHead(200, { "Content-Type": "text/html" });
    response.end(
      '<div id="watchlist-browse">Updated grid</div><p id="home-totals" class="home-totals" hx-swap-oob="outerHTML">3 watchlists, 3 items</p>',
    );
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const dom = new JSDOM(
    `<main class="home"><header class="home-header"><p id="home-totals" class="home-totals">2 watchlists, 3 items</p></header><watchlist-browser><form id="watchlist-search"></form><p id="browse-status" role="status"></p><span id="watchlist-refresh" hidden hx-get="/v2/watchlists" hx-trigger="watchlist-saved from:body" hx-target="#watchlist-browse" hx-select="#watchlist-browse" hx-select-oob="#watchlist-form, #home-totals" hx-swap="outerHTML" hx-sync="closest watchlist-browser:replace"></span><div id="watchlist-browse" aria-busy="false">Initial grid</div></watchlist-browser></main>`,
    {
      url: `http://127.0.0.1:${server.address().port}/v2/watchlists`,
      runScripts: "outside-only",
    },
  );
  try {
    const { window } = dom;
    patchCssEscape(window);
    patchXPathEvaluate(window);
    const ready = new Promise((resolve) =>
      window.document.addEventListener("htmx:load", resolve, { once: true }),
    );
    window.eval(fs.readFileSync(path.join(root, "static/vendor/htmx.min.js"), "utf8"));
    window.eval(fs.readFileSync(path.join(root, "static/browse.js"), "utf8"));
    await ready;
    const settled = new Promise((resolve) =>
      window.document.addEventListener("htmx:afterSettle", resolve, { once: true }),
    );
    emit(window, window.document.body, "watchlist-saved");
    await settled;
    assert.equal(window.document.getElementById("watchlist-browse").textContent, "Updated grid");
    assert.equal(
      window.document.getElementById("home-totals").textContent,
      "3 watchlists, 3 items",
    );
    assert.equal(
      window.document.getElementById("watchlist-browse").getAttribute("aria-busy"),
      "false",
    );
  } finally {
    dom.window.close();
    await new Promise((resolve) => server.close(resolve));
  }
});
