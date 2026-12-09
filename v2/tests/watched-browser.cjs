const { test } = require("node:test");
const assert = require("node:assert/strict");
const { fragment, page, postUrl } = require("./watched-browser-page.cjs");
const {
  attribute,
  click,
  hasClass,
  isHidden,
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
    await click(session.page, ".item-status");
    await waitFor(async () => (await pressed(session.page)) === "true", "optimistic press");
    assert.equal(
      await attribute(session.page, ".item-status", "hx-vals"),
      '{"isWatched":true,"updateWatchlistRecency":true}',
    );
    assert.equal(await hasClass(session.page, "article", "is-watched"), true);
    assert.equal(await isHidden(session.page, ".item-quiet-watch"), true);

    session.releases[0]();
    await waitFor(
      async () => /1\/1 Watched/.test(await progressText(session.page)),
      "swapped progress",
    );

    const request = session.requests[0];
    const params = new URLSearchParams(request.body);
    assert.equal(request.method, "POST");
    assert.equal(request.url, postUrl);
    assert.equal(request.headers["hx-request"], "true");
    assert.match(request.headers["content-type"], /application\/x-www-form-urlencoded/);
    assert.equal(params.get("isWatched"), "true");
    assert.equal(params.get("updateWatchlistRecency"), "true");
    assert.equal(await pressed(session.page), "true");
    assert.equal(
      await session.page.evaluate(() => document.querySelector(".item-quiet-watch")),
      null,
    );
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
    await click(session.page, ".item-quiet-watch");
    await waitFor(() => session.requests.length === 1, "quiet request");
    session.releases[0]();
    await waitFor(
      async () => /1\/1 Watched/.test(await progressText(session.page)),
      "swapped progress",
    );
    const params = new URLSearchParams(session.requests[0].body);
    assert.equal(params.get("isWatched"), "true");
    assert.equal(params.get("updateWatchlistRecency"), "false");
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
    await click(session.page, ".item-status");
    assert.equal(
      await session.page.evaluate(() =>
        document.querySelector(".timeline").getAttribute("aria-busy"),
      ),
      "true",
    );
    assert.equal(
      await session.page.evaluate(() => document.querySelector(".item-quiet-watch").disabled),
      true,
    );
    await waitFor(() => session.requests.length === 1, "first request");
    await click(session.page, ".item-quiet-watch");
    await new Promise((resolve) => setTimeout(resolve, 100));
    assert.equal(session.requests.length, 1);

    session.releases[0]();
    await waitFor(
      () =>
        session.page.evaluate(
          () => document.querySelector(".timeline")?.getAttribute("aria-busy") !== "true",
        ),
      "busy cleared",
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
    await click(session.page, ".item-status");
    await waitFor(async () => (await pressed(session.page)) === "true", "optimistic press");
    session.releases[0]();
    await waitFor(
      () => session.requests.length === 2 && typeof session.releases[1] === "function",
      "recovery GET",
    );
    session.releases[1]();
    await waitFor(async () => (await pressed(session.page)) === "false", "dropped flag");
    assert.deepEqual(
      session.requests.map((request) => request.method),
      ["POST", "GET"],
    );
    assert.equal(session.requests[1].url, pageUrl);
    assert.equal(await hasClass(session.page, "article", "is-watched"), false);
    assert.equal(await isHidden(session.page, ".item-quiet-watch"), false);
    assert.match(await progressText(session.page), /0\/1 Watched/);
  } finally {
    await session.close();
  }
});
