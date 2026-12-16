const { describe, test, before, after } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const { launchPinnedBrowser } = require("../tools/playwright-browser.cjs");
const { startServer, stopServer } = require("./layout-server.cjs");

const browserNames = (process.env.PLAYWRIGHT_BROWSERS ?? "chromium")
  .split(",")
  .map((name) => name.trim())
  .filter(Boolean);

let server;

before(async () => {
  server = await startServer();
});

after(async () => {
  if (server) {
    await stopServer(server.child);
    fs.rmSync(server.temporaryDirectory, { recursive: true, force: true });
  }
});

function injectMovieHits(page, prefix) {
  return page.evaluate((idPrefix) => {
    const results = document.getElementById("search-results");
    results.innerHTML = `<div id="search-grid" class="search-grid">
      ${[1, 2, 3]
        .map(
          (number) => `
        <article class="search-hit">
          <form class="search-hit-open">
            <input type="hidden" name="provider" value="custom" />
            <input type="hidden" name="providerId" value="${idPrefix}-${number}" />
            <input type="hidden" name="mediaType" value="movie" />
            <input type="hidden" name="title" value="Batch Movie ${number}" />
            <input type="hidden" name="year" value="202${number}" />
            <input type="hidden" name="releaseDate" value="202${number}-01-01" />
            <button
              type="button"
              id="batch-hit-${number}"
              class="search-hit-button"
              hx-get="/search/detail"
              hx-include="closest form, #search-preferred-watchlist"
              hx-target="#search-dialog"
              hx-swap="innerHTML"
              hx-sync="#search-dialog:replace"
            >Batch Movie ${number}</button>
          </form>
        </article>`,
        )
        .join("")}
    </div>`;
    window.htmx.process(results);
  }, prefix);
}

async function openWithoutStaleBlink(page, buttonSelector, expectedTitle) {
  await page.evaluate(() => {
    const dialog = document.getElementById("search-dialog");
    window.__observedStaleTitles = [];
    window.__blinkObserver?.disconnect();
    window.__blinkObserver = new MutationObserver(() => {
      if (!dialog.open) return;
      const heading = dialog.querySelector("#search-dialog-title")?.textContent?.trim();
      if (heading) window.__observedStaleTitles.push(heading);
    });
    window.__blinkObserver.observe(dialog, { attributes: true, attributeFilter: ["open"] });
  });
  await page.click(buttonSelector);
  await page.waitForFunction(
    (title) =>
      document.getElementById("search-dialog")?.open === true &&
      document.querySelector("#search-dialog-title")?.textContent?.trim() === title,
    expectedTitle,
  );
  const titles = await page.evaluate(() => {
    window.__blinkObserver?.disconnect();
    return window.__observedStaleTitles;
  });
  assert.deepEqual(titles, [expectedTitle]);
}

async function checkSequentialAdds(browser, url, prefix) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
  try {
    await page.goto(`${server.baseURL}${url}`, { waitUntil: "networkidle", timeout: 60_000 });
    await injectMovieHits(page, prefix);
    await page.route("**/search/detail*", async (route) => {
      await new Promise((resolve) => setTimeout(resolve, 60));
      await route.continue();
    });

    await openWithoutStaleBlink(page, "#batch-hit-1", "Batch Movie 1");
    await page.click("#search-dialog .search-watchlist-summary");
    await page.click(
      '#search-watchlist-options label.search-watchlist-option:has(input[value="41"])',
    );

    const afterSelect = await page.evaluate(() => ({
      detailsOpen: document.querySelector("#search-dialog details.search-watchlist-picker")?.open,
      checked: document.querySelector('#search-add-form input[name="watchlistId"]:checked')?.value,
      summaryName: document.querySelector("#search-dialog [data-search-target-name]")?.textContent,
    }));
    assert.equal(afterSelect.checked, "41");
    assert.equal(afterSelect.detailsOpen, false);
    assert.match(afterSelect.summaryName, /Café/);

    await page.click("#search-dialog .search-add-submit");
    await page.waitForFunction(() => !document.getElementById("search-dialog")?.open);

    await openWithoutStaleBlink(page, "#batch-hit-2", "Batch Movie 2");
    const secondChecked = await page.evaluate(
      () => document.querySelector('#search-add-form input[name="watchlistId"]:checked')?.value,
    );
    assert.equal(secondChecked, "41");
    await page.click("#search-dialog .search-add-submit");
    await page.waitForFunction(() => !document.getElementById("search-dialog")?.open);

    await openWithoutStaleBlink(page, "#batch-hit-3", "Batch Movie 3");
    const thirdChecked = await page.evaluate(
      () => document.querySelector('#search-add-form input[name="watchlistId"]:checked')?.value,
    );
    assert.equal(thirdChecked, "41");
  } finally {
    await page.close();
  }
}

for (const browserName of browserNames) {
  describe(`${browserName}: search sequential destination adds`, () => {
    let browser;

    before(async () => {
      browser = await launchPinnedBrowser(browserName);
    });

    after(async () => {
      if (browser) await browser.close();
    });

    test("keeps chosen destination across 3 adds without stale modal blink on /search?watchlist=42", () =>
      checkSequentialAdds(browser, "/search?watchlist=42", "scoped-batch"));

    test("keeps chosen destination across 3 adds without stale modal blink on /search", () =>
      checkSequentialAdds(browser, "/search", "unscoped-batch"));
  });
}
