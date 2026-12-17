const { test } = require("node:test");
const assert = require("node:assert/strict");
const {
  article,
  collapseAndMergeSteps,
  fragment,
  pageWithTimeline,
  postUrl,
  progress,
  splitAndNextCases,
} = require("./watched-browser-page.cjs");
const {
  afterSettle,
  click,
  openPage,
  pressed,
  progressText,
  waitFor,
} = require("./watched-browser-harness.cjs");

function timelineIds(window) {
  return [...window.document.querySelector(".timeline").children].map((element) => element.id);
}

async function performClick(session, selector) {
  const count = session.requests.length;
  click(session.window, selector);
  await waitFor(() => session.requests.length === count + 1);
  const settled = afterSettle(session.window);
  session.releases[count]();
  await settled;
}

test("status click sends the explicit flag, swaps only the toggled row, preserves siblings, and replaces progress", async () => {
  const session = await openPage((_request, response, body) => {
    const watched = new URLSearchParams(body).get("isWatched") === "true";
    response.writeHead(200, { "content-type": "text/html" });
    response.end(fragment(watched));
  });
  try {
    const originalSibling = session.window.document.getElementById("timeline-item-102");
    click(session.window, "#timeline-item-101 .item-status");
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
    assert.equal(
      session.window.document.querySelector("#timeline-item-101 .item-quiet-watch"),
      null,
    );
    assert.equal(session.window.document.getElementById("timeline-item-102"), originalSibling);
    assert.match(progressText(session.window), /1\/2 Watched/);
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
    await performClick(session, "#timeline-item-101 .item-quiet-watch");
    const params = new URLSearchParams(session.requests[0].body);
    assert.equal(params.get("isWatched"), "true");
    assert.equal(params.get("updateWatchlistRecency"), "false");
    assert.match(progressText(session.window), /1\/2 Watched/);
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
    click(session.window, "#timeline-item-101 .item-status");
    await waitFor(() => session.requests.length === 1);
    assert.equal(
      session.window.document.querySelector("#timeline-item-101 .item-quiet-watch").disabled,
      true,
    );
    assert.equal(
      session.window.document.querySelector("#timeline-item-101 .item-status").disabled,
      true,
    );
    click(session.window, "#timeline-item-101 .item-quiet-watch");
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
    click(session.window, "#timeline-item-101 .item-status");
    await waitFor(() => session.requests.length === 1);
    const done = new Promise((resolve) => {
      session.window.document.addEventListener("htmx:afterRequest", resolve, { once: true });
    });
    session.releases[0]();
    await done;
    assert.equal(pressed(session.window), "false");
    assert.equal(
      session.window.document.getElementById("timeline-item-101").classList.contains("is-watched"),
      false,
    );
    assert.equal(session.window.document.getElementById("request-error").hidden, false);
    assert.match(progressText(session.window), /0\/2 Watched/);
  } finally {
    await session.close();
  }
});

test("watched-run OOB swaps collapse, merge previous, and bridge runs in jsdom", async () => {
  let step = 0;
  const html = pageWithTimeline(
    [101, 102, 103, 104]
      .map((id) => article(id, `Item ${id}`, false, { unwatched: true }))
      .join(""),
    "0/4 Watched",
  );
  const session = await openPage((_request, response) => {
    response.writeHead(200, { "content-type": "text/html" });
    response.end(collapseAndMergeSteps[step]);
    step += 1;
  }, html);
  try {
    const untouched103 = session.window.document.getElementById("timeline-item-103");
    await performClick(session, "#timeline-item-101 .item-status");
    assert.deepEqual(timelineIds(session.window), [
      "watched-run-101",
      "timeline-item-102",
      "timeline-item-103",
      "timeline-item-104",
    ]);
    assert.equal(session.window.document.getElementById("timeline-item-103"), untouched103);

    await performClick(session, "#timeline-item-102 .item-status");
    assert.deepEqual(timelineIds(session.window), [
      "watched-run-101",
      "timeline-item-103",
      "timeline-item-104",
    ]);
    assert.equal(
      session.window.document.getElementById("watched-run-101").dataset.watchedRunIds,
      "101,102",
    );

    await performClick(session, "#timeline-item-104 .item-status");
    await performClick(session, "#timeline-item-103 .item-status");
    assert.deepEqual(timelineIds(session.window), ["watched-run-101"]);
    assert.equal(
      session.window.document.getElementById("watched-run-101").dataset.watchedRunIds,
      "101,102,103,104",
    );
  } finally {
    await session.close();
  }
});

test("watched-run OOB swaps merge into next and split middle, end, start, and sole runs", async () => {
  for (const scenario of splitAndNextCases) {
    const session = await openPage(
      (_request, response) => {
        response.writeHead(200, { "content-type": "text/html" });
        response.end(`${scenario.patch}${progress("1/3 Watched", true)}`);
      },
      pageWithTimeline(scenario.initial, "2/3 Watched"),
    );
    try {
      await performClick(session, scenario.clickSelector);
      assert.deepEqual(timelineIds(session.window), scenario.expectedIds);
      for (const [id, runIds] of Object.entries(scenario.expectedRunIds)) {
        assert.equal(session.window.document.getElementById(id).dataset.watchedRunIds, runIds);
      }
    } finally {
      await session.close();
    }
  }
});
