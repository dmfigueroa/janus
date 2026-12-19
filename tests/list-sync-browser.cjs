const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const {
  click,
  hold,
  liveGen,
  mixedPage,
  open,
  page,
  root,
  waitFor,
} = require("./list-sync-session.cjs");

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

test("a detached in-list trigger does not stall the next queued request", async () => {
  const session = await open(mixedPage("/search-a"));
  const release = hold(session.gates, "/search-a");
  try {
    await click(session.dom.window, "search-a");
    assert.equal(await waitFor(() => session.seen.includes("/search-a")), true);
    await click(session.dom.window, "card");
    await click(session.dom.window, "search-b");
    assert.deepEqual(session.seen, ["/search-a"]);
    release();
    assert.equal(await waitFor(() => liveGen(session.dom.window) === "/search-b"), true);
    assert.deepEqual(session.seen, ["/search-a", "/search-b"]);
    assert.equal(session.connectedSwaps.every(Boolean), true);
  } finally {
    release();
    await session.close();
  }
});

test("a queued in-list trigger still runs when the list stays connected", async () => {
  const session = await open(mixedPage("/noop"));
  const releaseNoop = hold(session.gates, "/noop");
  const releaseCard = hold(session.gates, "/card");
  try {
    await click(session.dom.window, "search-a");
    assert.equal(await waitFor(() => session.seen.includes("/noop")), true);
    await click(session.dom.window, "card");
    await click(session.dom.window, "search-b");
    assert.deepEqual(session.seen, ["/noop"]);
    releaseNoop();
    assert.equal(await waitFor(() => session.seen.includes("/card")), true);
    await new Promise((resolve) => setTimeout(resolve, 50));
    assert.deepEqual(session.seen, ["/noop", "/card"]);
    releaseCard();
    assert.equal(await waitFor(() => liveGen(session.dom.window) === "/search-b"), true);
    assert.deepEqual(session.seen, ["/noop", "/card", "/search-b"]);
    assert.equal(session.connectedSwaps.every(Boolean), true);
  } finally {
    releaseNoop();
    releaseCard();
    await session.close();
  }
});

test("card, undo, search, refresh, and pagination share #list-requests", () => {
  const read = (name) => fs.readFileSync(path.join(root, "templates", name), "utf8");
  assert.equal(
    (read("watchlist-card.html").match(/hx-sync="#list-requests:queue all"/g) ?? []).length,
    2,
  );
  assert.equal(
    (read("watchlist-card-menu.html").match(/hx-sync="#list-requests:queue all"/g) ?? []).length,
    3,
  );
  for (const name of [
    "notification-oob.html",
    "watchlists.html",
    "watchlist-lifecycle-sections.html",
    "watchlist-browse-more.html",
    "watch-now.html",
    "lineup-detail.html",
  ]) {
    assert.match(read(name), /hx-sync="#list-requests:queue all"/);
  }
  for (const name of ["watchlists.html", "watch-now.html", "lineup-detail.html"]) {
    assert.match(read(name), /id="list-requests"/);
  }
});
