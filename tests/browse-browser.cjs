const { test } = require("node:test");
const assert = require("node:assert/strict");
const { JSDOM } = require("jsdom");
const fs = require("node:fs");
const path = require("node:path");
const mergeHarness = require("./watchlist-merge-harness.cjs");
const root = path.resolve(__dirname, "..");

function page(cardHeights) {
  const cards = cardHeights
    .map(
      (_, index) =>
        `<div class="watchlist-card" data-card="${index}"><a class="card-cover"></a></div>`,
    )
    .join("");
  return `<div id="list-requests">
    <form id="watchlist-search"></form>
    <div id="watchlist-browse">
      <div class="browse-heading"><h2 tabindex="-1">Search results</h2></div>
      <div class="watchlist-grid">${cards}<a class="watchlist-card create-tile">Create</a></div>
      <a data-page-link>Next page</a>
    </div>
  </div>`;
}

function setHeights(window, heights) {
  window.document.querySelectorAll(".card-cover").forEach((cover, index) => {
    cover.getBoundingClientRect = () => ({ height: heights[index] });
  });
}

function openPage(heights) {
  const dom = new JSDOM(page(heights), {
    url: "https://janus.example/watchlists",
    runScripts: "outside-only",
  });
  const style = dom.window.document.createElement("style");
  style.textContent = fs.readFileSync(path.join(root, "static/app.css"), "utf8");
  dom.window.document.head.append(style);
  setHeights(dom.window, heights);
  return dom;
}

test("create tile geometry is owned by CSS across resizes and swapped grids", () => {
  const dom = openPage([410, 460]);
  const { window } = dom;
  const tile = window.document.querySelector(".create-tile");
  setHeights(window, [500, 520]);
  window.dispatchEvent(new window.Event("resize"));
  assert.equal(tile.style.height, "");
  assert.equal(window.getComputedStyle(tile).aspectRatio, "2 / 3");

  window.document.querySelector(".watchlist-grid").replaceChildren(
    Object.assign(window.document.createElement("div"), {
      className: "watchlist-card",
      innerHTML: '<a class="card-cover"></a>',
    }),
    Object.assign(window.document.createElement("a"), {
      className: "watchlist-card create-tile",
    }),
  );
  window.document.querySelector(".card-cover").getBoundingClientRect = () => ({ height: 380 });
  window.document.dispatchEvent(new window.CustomEvent("htmx:afterSwap", { bubbles: true }));
  const swappedTile = window.document.querySelector(".create-tile");
  assert.equal(swappedTile.style.height, "");
  assert.equal(window.getComputedStyle(swappedTile).aspectRatio, "2 / 3");
  dom.window.close();
});

test("browse templates use infinite-scroll sentinel, lookahead CSS, and lifecycle sections above the grid", () => {
  const watchlistsTemplate = fs.readFileSync(path.join(root, "templates/watchlists.html"), "utf8");
  const browseTemplate = fs.readFileSync(
    path.join(root, "templates/watchlist-browse.html"),
    "utf8",
  );
  const moreTemplate = fs.readFileSync(
    path.join(root, "templates/watchlist-browse-more.html"),
    "utf8",
  );
  const css = fs.readFileSync(path.join(root, "static/app.css"), "utf8");
  assert.ok(watchlistsTemplate.includes('hx-indicator="#watchlist-browse, #browse-indicator"'));
  assert.ok(watchlistsTemplate.includes('hx-include="#browse-loaded"'));
  assert.ok(
    browseTemplate.indexOf('id="watchlist-lifecycle-sections"') <
      browseTemplate.indexOf('id="watchlist-grid"'),
  );
  assert.ok(moreTemplate.includes('hx-trigger="intersect"'));
  assert.ok(!moreTemplate.includes("once"));
  assert.ok(moreTemplate.includes('hx-swap="outerHTML"'));
  assert.ok(moreTemplate.includes("data-browse-more-link"));
  assert.ok(css.includes(".watchlist-browse.htmx-request"));
  assert.ok(css.includes("content-visibility: auto"));
  assert.ok(css.includes("contain-intrinsic-size"));
});

test("merge selection restores on cards lazy-loaded inside a collapsed section", async () => {
  await mergeHarness.withPage(
    (request, response) => {
      const url = new URL(request.url, "http://127.0.0.1");
      if (url.pathname === "/watchlists/sections/completed") {
        response
          .writeHead(200, { "content-type": "text/html" })
          .end(mergeHarness.card(41, "Alpha"));
        return;
      }
      const section = `<details id="watchlist-section-completed" hx-get="/watchlists/sections/completed" hx-trigger="toggle[this.open && !!this.querySelector('.section-loading')]" hx-target="#watchlist-section-body-completed" hx-swap="innerHTML"><summary>Completed (1)</summary><div id="watchlist-section-body-completed"><p class="section-loading">Loading…</p></div></details>`;
      response
        .writeHead(200, { "content-type": "text/html" })
        .end(
          mergeHarness.page(
            `${mergeHarness.card(41, "Alpha")}${mergeHarness.card(42, "Beta")}${section}`,
          ),
        );
    },
    async (win, doc) => {
      mergeHarness.selectBoth(doc);
      const swapped = mergeHarness.settled(
        doc,
        (target) => target?.id === "watchlist-section-body-completed",
      );
      const details = doc.getElementById("watchlist-section-completed");
      details.open = true;
      details.dispatchEvent(new win.Event("toggle"));
      await swapped;
      const loaded = doc.querySelector(
        '#watchlist-section-body-completed .merge-toggle-input[value="41"]',
      );
      assert.equal(loaded?.checked, true);
    },
  );
});
