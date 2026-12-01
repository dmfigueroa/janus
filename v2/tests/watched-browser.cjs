const { test } = require("node:test");
const assert = require("node:assert/strict");
const { fragment, page, postUrl } = require("./watched-browser-page.cjs");
const {
  afterSettle,
  click,
  openPage,
  pageUrl,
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
    await waitFor(() => session.requests.length === 1 && pressed(session.window) === "true");
    const button = session.window.document.querySelector(".item-status");
    assert.equal(
      button.getAttribute("hx-vals"),
      '{"isWatched":true,"updateWatchlistRecency":true}',
    );
    assert.equal(
      session.window.document.querySelector("article").classList.contains("is-watched"),
      true,
    );
    assert.equal(session.window.document.querySelector(".item-quiet-watch").hidden, true);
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

test("a second watch click is dropped while the first request is open", async () => {
  const session = await openPage((_request, response) => {
    response.writeHead(200, { "content-type": "text/html" });
    response.end(fragment(true));
  });
  try {
    click(session.window, ".item-status");
    assert.equal(
      session.window.document.querySelector(".timeline").getAttribute("aria-busy"),
      "true",
    );
    assert.equal(session.window.document.querySelector(".item-quiet-watch").disabled, true);
    await waitFor(() => session.requests.length === 1);
    click(session.window, ".item-quiet-watch");
    await new Promise((resolve) => setTimeout(resolve, 50));
    assert.equal(session.requests.length, 1);
    const settled = afterSettle(session.window);
    session.releases[0]();
    await settled;
    assert.notEqual(
      session.window.document.querySelector(".timeline").getAttribute("aria-busy"),
      "true",
    );
  } finally {
    await session.close();
  }
});

test("a failed watch reloads the timeline and drops the optimistic flag", async () => {
  const session = await openPage((request, response) => {
    if (request.method === "POST") {
      response.writeHead(404, { "content-type": "application/json" });
      response.end(
        JSON.stringify({ success: false, code: "not_found", message: "Item not found." }),
      );
      return;
    }
    response.writeHead(200, { "content-type": "text/html" });
    response.end(page(false));
  });
  try {
    click(session.window, ".item-status");
    await waitFor(() => session.requests.length === 1 && pressed(session.window) === "true");
    session.releases[0]();
    await waitFor(() => session.requests.length === 2 && typeof session.releases[1] === "function");
    session.releases[1]();
    await waitFor(() => pressed(session.window) === "false");
    assert.deepEqual(
      session.requests.map((request) => request.method),
      ["POST", "GET"],
    );
    assert.equal(session.requests[1].url, pageUrl);
    assert.equal(
      session.window.document.querySelector("article").classList.contains("is-watched"),
      false,
    );
    assert.equal(session.window.document.querySelector(".item-quiet-watch").hidden, false);
    assert.match(progressText(session.window), /0\/1 Watched/);
  } finally {
    await session.close();
  }
});
