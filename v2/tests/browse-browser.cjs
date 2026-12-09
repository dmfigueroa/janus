const { test } = require("node:test");
const assert = require("node:assert/strict");
const mergeHarness = require("./watchlist-merge-harness.cjs");
const { openPage } = require("./playwright-session.cjs");

function browsePage(cardCount) {
  const cards = Array.from(
    { length: cardCount },
    (_, index) =>
      `<div class="watchlist-card" data-card="${index}"><a class="card-cover"></a></div>`,
  ).join("");
  return `<link rel="stylesheet" href="/static/vendor/open-props.min.css" />
    <link rel="stylesheet" href="/static/app.css" />
    <watchlist-browser>
      <form id="watchlist-search"></form>
      <p id="browse-status" role="status"></p>
      <div id="watchlist-browse" aria-busy="false">
        <div class="browse-heading"><h2 tabindex="-1">Search results</h2></div>
        <div class="watchlist-grid">${cards}<a class="watchlist-card create-tile">Create</a></div>
        <a data-page-link>Next page</a>
      </div>
    </watchlist-browser>
    <script src="/static/browse.js"></script>`;
}

function openBrowsePage(cardCount) {
  return openPage({
    markup: browsePage(cardCount),
    respond: async (_request, response) => {
      response.writeHead(204);
      response.end();
    },
  });
}

test("create tile geometry is owned by CSS across resizes and swapped grids", async () => {
  const session = await openBrowsePage(2);
  try {
    const page = session.page;
    const tileState = () =>
      page.evaluate(() => {
        const tile = document.querySelector(".create-tile");
        return { height: tile.style.height, aspectRatio: getComputedStyle(tile).aspectRatio };
      });
    assert.deepEqual(await tileState(), { height: "", aspectRatio: "2 / 3" });
    await page.evaluate(() => window.dispatchEvent(new Event("resize")));
    assert.deepEqual(await tileState(), { height: "", aspectRatio: "2 / 3" });

    await page.evaluate(() => {
      document.querySelector(".watchlist-grid").replaceChildren(
        Object.assign(document.createElement("div"), {
          className: "watchlist-card",
          innerHTML: '<a class="card-cover"></a>',
        }),
        Object.assign(document.createElement("a"), {
          className: "watchlist-card create-tile",
        }),
      );
      document.dispatchEvent(new CustomEvent("htmx:afterSwap", { bubbles: true }));
    });
    assert.deepEqual(await tileState(), { height: "", aspectRatio: "2 / 3" });
  } finally {
    await session.close();
  }
});

test("search status and continuation lifecycle stay inside the Watchlist browser", async () => {
  const session = await openBrowsePage(0);
  try {
    const results = await session.page.evaluate(() => {
      const browser = document.querySelector("watchlist-browser");
      const browse = browser.querySelector("#watchlist-browse");
      const search = browser.querySelector("#watchlist-search");
      const pageLink = browser.querySelector("[data-page-link]");
      const searchRequest = {};
      const pageRequest = {};
      const event = (type, xhr, element, successful = false) =>
        new CustomEvent(type, {
          bubbles: true,
          detail: { xhr, successful, requestConfig: { elt: element } },
        });

      search.dispatchEvent(event("htmx:beforeRequest", searchRequest, search));
      const afterFirst = browse.getAttribute("aria-busy");

      pageLink.dispatchEvent(event("htmx:beforeRequest", pageRequest, pageLink));
      pageLink.remove();
      browse.dispatchEvent(event("htmx:afterSwap", pageRequest, pageLink));
      const focusedHeading = document.activeElement === browse.querySelector(".browse-heading h2");

      browser.dispatchEvent(event("htmx:afterRequest", pageRequest, pageLink, true));
      const afterPage = browse.getAttribute("aria-busy");
      browser.dispatchEvent(event("htmx:afterRequest", searchRequest, search, true));
      const afterSearch = browse.getAttribute("aria-busy");

      const unrelated = document.createElement("button");
      document.body.append(unrelated);
      unrelated.dispatchEvent(event("htmx:responseError", {}, unrelated));
      const statusAfterUnrelated = browser.querySelector("#browse-status").textContent;

      search.dispatchEvent(event("htmx:beforeRequest", searchRequest, search));
      search.dispatchEvent(event("htmx:sendError", searchRequest, search));
      const statusAfterSendError = browser.querySelector("#browse-status").textContent;
      browser.dispatchEvent(event("htmx:afterRequest", searchRequest, search));
      return {
        afterFirst,
        focusedHeading,
        afterPage,
        afterSearch,
        statusAfterUnrelated,
        statusAfterSendError,
        afterFailure: browse.getAttribute("aria-busy"),
      };
    });
    assert.deepEqual(results, {
      afterFirst: "true",
      focusedHeading: true,
      afterPage: "true",
      afterSearch: "false",
      statusAfterUnrelated: "",
      statusAfterSendError: "Unable to load watchlists. Please try again.",
      afterFailure: "false",
    });
  } finally {
    await session.close();
  }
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
      const section = `<details id="watchlist-section-completed" hx-get="/watchlists/sections/completed" hx-trigger="toggle[this.open] once" hx-target="#watchlist-section-body-completed" hx-swap="innerHTML"><summary>Completed (1)</summary><div id="watchlist-section-body-completed"></div></details>`;
      response
        .writeHead(200, { "content-type": "text/html" })
        .end(
          mergeHarness.page(
            `${mergeHarness.card(41, "Alpha")}${mergeHarness.card(42, "Beta")}${section}`,
          ),
        );
    },
    async (page) => {
      await mergeHarness.selectBoth(page);
      await page.evaluate(() => {
        const details = document.getElementById("watchlist-section-completed");
        details.open = true;
        details.dispatchEvent(new Event("toggle"));
      });
      await page.waitForFunction(
        () =>
          document.querySelector(
            '#watchlist-section-body-completed .merge-toggle-input[value="41"]',
          )?.checked === true,
      );
    },
  );
});
