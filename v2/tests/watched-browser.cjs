const { test } = require("node:test");
const assert = require("node:assert/strict");
const { fragment, postUrl } = require("./watched-browser-page.cjs");
const {
  afterSettle,
  click,
  openPage,
  pressed,
  progressText,
  waitFor,
} = require("./watched-browser-harness.cjs");

test("status click sends the explicit flag, swaps the row, and replaces progress", async () => {
  const session = await openPage((_request, response, body) => {
    const watched = new URLSearchParams(body).get("isWatched") === "true";
    response.writeHead(200, { "content-type": "text/html" });
    response.end(fragment(watched));
  });
  try {
    click(session.window, ".item-status");
    await waitFor(() => session.requests.length === 1);
    assert.equal(
      session.window.document.querySelector(".timeline").classList.contains("htmx-request"),
      true,
    );
    const settled = afterSettle(session.window);
    session.releases[0]();
    await settled;
    const params = new URLSearchParams(session.requests[0].body);
    assert.equal(session.requests[0].method, "POST");
    assert.equal(session.requests[0].url, postUrl);
    assert.equal(session.requests[0].headers["hx-request"], "true");
    assert.match(session.requests[0].headers["content-type"], /application\/x-www-form-urlencoded/);
    assert.equal(params.get("isWatched"), "true");
    assert.equal(params.get("updateWatchlistRecency"), "true");
    assert.equal(pressed(session.window), "true");
    assert.equal(session.window.document.querySelector(".item-quiet-watch"), null);
    assert.match(progressText(session.window), /1\/1 Watched/);
  } finally {
    await session.close();
  }
});

test("quiet watch sends watched without recency", async () => {
  const session = await openPage((_request, response, body) => {
    assert.equal(new URLSearchParams(body).get("updateWatchlistRecency"), "false");
    response.writeHead(200, { "content-type": "text/html" });
    response.end(fragment(true));
  });
  try {
    click(session.window, ".item-quiet-watch");
    await waitFor(() => session.requests.length === 1);
    const settled = afterSettle(session.window);
    session.releases[0]();
    await settled;
    const params = new URLSearchParams(session.requests[0].body);
    assert.equal(params.get("isWatched"), "true");
    assert.equal(params.get("updateWatchlistRecency"), "false");
    assert.match(progressText(session.window), /1\/1 Watched/);
  } finally {
    await session.close();
  }
});

test("a second watch click is disabled by hx-disabled-elt while the first request is open", async () => {
  const session = await openPage((_request, response) => {
    response.writeHead(200, { "content-type": "text/html" });
    response.end(fragment(true));
  });
  try {
    click(session.window, ".item-status");
    await waitFor(() => session.requests.length === 1);
    assert.equal(session.window.document.querySelector(".item-quiet-watch").disabled, true);
    assert.equal(session.window.document.querySelector(".item-status").disabled, true);
    click(session.window, ".item-quiet-watch");
    await new Promise((resolve) => setTimeout(resolve, 50));
    assert.equal(session.requests.length, 1);
    const settled = afterSettle(session.window);
    session.releases[0]();
    await settled;
    assert.equal(
      session.window.document.querySelector(".timeline").classList.contains("htmx-request"),
      false,
    );
  } finally {
    await session.close();
  }
});

test("a failed watch preserves the server state and reports the error banner without watched.js", async () => {
  const session = await openPage((_request, response) => {
    response.writeHead(404, { "content-type": "application/json" });
    response.end(JSON.stringify({ success: false, code: "not_found", message: "Item not found." }));
  });
  try {
    click(session.window, ".item-status");
    await waitFor(() => session.requests.length === 1);
    const done = new Promise((resolve) => {
      session.window.document.addEventListener("htmx:afterRequest", resolve, { once: true });
    });
    session.releases[0]();
    await done;
    assert.equal(pressed(session.window), "false");
    assert.equal(
      session.window.document.querySelector("article").classList.contains("is-watched"),
      false,
    );
    assert.equal(session.window.document.getElementById("request-error").hidden, false);
    assert.match(progressText(session.window), /0\/1 Watched/);
  } finally {
    await session.close();
  }
});
