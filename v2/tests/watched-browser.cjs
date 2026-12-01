const { test } = require("node:test");
const assert = require("node:assert/strict");
const { JSDOM } = require("jsdom");
const fs = require("node:fs");
const http = require("node:http");
const path = require("node:path");
const { patchCssEscape, patchXPathEvaluate } = require("./jsdom-polyfills.cjs");
const { fragment, page, postUrl } = require("./watched-browser-page.cjs");

const root = path.resolve(__dirname, "..");
const pageUrl = "/v2/watchlists/41?unwatched=false";

function whenHtmxLoaded(window) {
  return new Promise((resolve) => {
    window.document.addEventListener("htmx:load", () => resolve(), { once: true });
  });
}

function waitFor(predicate) {
  const deadline = Date.now() + 2000;
  return new Promise((resolve, reject) => {
    const timer = setInterval(() => {
      if (predicate()) {
        clearInterval(timer);
        resolve();
      } else if (Date.now() > deadline) {
        clearInterval(timer);
        reject(new Error("timed out waiting for the watched request to settle"));
      }
    }, 10);
  });
}

async function openPage(respond) {
  const requests = [];
  const releases = [];
  const server = http.createServer((request, response) => {
    let body = "";
    request.on("data", (chunk) => {
      body += chunk;
    });
    request.on("end", async () => {
      let release = () => {};
      const held = new Promise((resolve) => {
        release = resolve;
      });
      releases.push(release);
      requests.push({ method: request.method, url: request.url, body, headers: request.headers });
      await held;
      respond(request, response, body);
    });
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const dom = new JSDOM(page(false), {
    url: `http://127.0.0.1:${server.address().port}${pageUrl}`,
    runScripts: "outside-only",
  });
  const { window } = dom;
  patchCssEscape(window);
  patchXPathEvaluate(window);
  const ready = whenHtmxLoaded(window);
  window.eval(fs.readFileSync(path.join(root, "static/vendor/htmx.min.js"), "utf8"));
  window.eval(fs.readFileSync(path.join(root, "static/watched.js"), "utf8"));
  await ready;
  return {
    window,
    requests,
    releases,
    close: async () => {
      dom.window.close();
      await new Promise((resolve) => server.close(resolve));
    },
  };
}

function click(window, selector) {
  window.document
    .querySelector(selector)
    .dispatchEvent(new window.MouseEvent("click", { bubbles: true, cancelable: true }));
}

function pressed(window) {
  return window.document.querySelector(".item-status").getAttribute("aria-pressed");
}

function progressText(window) {
  return window.document.getElementById("watchlist-progress").textContent;
}

function afterSettle(window) {
  return new Promise((resolve) => {
    window.document.addEventListener("htmx:afterSettle", resolve, { once: true });
  });
}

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
    await waitFor(() => pressed(session.window) === "true");
    session.releases[0]();
    await waitFor(() => session.requests.length === 2);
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
