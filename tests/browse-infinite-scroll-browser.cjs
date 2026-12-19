const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const { launchPinnedBrowser } = require("../tools/playwright-browser.cjs");
const { startServer, stopServer } = require("./layout-server.cjs");

const cardsSelector = "#watchlist-grid .watchlist-card[data-watchlist-id]";

async function expectRefresh(page, trigger, previousScroll, label) {
  const hit = page.waitForResponse((response) => response.url().includes("/watchlists?loaded="));
  await page.evaluate(trigger);
  await hit;
  await page.waitForFunction((sel) => document.querySelectorAll(sel).length === 100, cardsSelector);
  const nextScroll = await page.evaluate(() => window.scrollY);
  assert.ok(
    Math.abs(nextScroll - previousScroll) < 80,
    `${label}: ${previousScroll} -> ${nextScroll}`,
  );
  return nextScroll;
}

async function verifyBrowse(page, baseURL) {
  await page.goto(`${baseURL}/watchlists`, { waitUntil: "networkidle" });
  const lifecycle = await page.locator(".watchlist-section").first().boundingBox();
  const grid = await page.locator("#watchlist-grid").boundingBox();
  assert.ok(lifecycle.y + lifecycle.height <= grid.y + 1);
  assert.equal(await page.locator(cardsSelector).count(), 50);
  assert.equal(await page.locator(".pagination").count(), 0);
  assert.deepEqual(
    await page.evaluate(
      (sel) =>
        [0, 12].map((i) => getComputedStyle(document.querySelectorAll(sel)[i]).contentVisibility),
      cardsSelector,
    ),
    ["visible", "auto"],
  );

  const first = await page.locator(cardsSelector).first().elementHandle();
  await page.locator(cardsSelector).nth(44).scrollIntoViewIfNeeded();
  await page.waitForFunction((sel) => document.querySelectorAll(sel).length === 100, cardsSelector);
  assert.equal(await first.evaluate((el) => el.isConnected), true);
  assert.equal(await page.locator("#browse-loaded").inputValue(), "100");

  const card75 = page.locator(cardsSelector).nth(74);
  const id75 = await card75.getAttribute("data-watchlist-id");
  await card75.evaluate((element) => element.scrollIntoView({ block: "center" }));
  await page.evaluate(
    () => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))),
  );
  const scrollBefore = await page.evaluate(() => window.scrollY);
  assert.ok(scrollBefore > 6000, `expected deep scroll to card 75, got ${scrollBefore}`);
  await card75.locator(".card-rotation-button.is-watch").click();
  await page.locator(`.watchlist-card[data-watchlist-id="${id75}"]`).waitFor({ state: "detached" });
  assert.equal(await page.locator(cardsSelector).count(), 100);
  const scrollAfterWatch = await page.evaluate(() => window.scrollY);
  assert.ok(
    Math.abs(scrollAfterWatch - scrollBefore) < 80,
    `watch scroll drifted: ${scrollBefore} -> ${scrollAfterWatch}`,
  );

  const afterSse = await expectRefresh(
    page,
    () =>
      document.body.dispatchEvent(
        new CustomEvent("live-invalidate", { bubbles: true, detail: { full: true } }),
      ),
    scrollAfterWatch,
    "live-invalidate",
  );
  await expectRefresh(
    page,
    () => {
      for (const type of ["pagehide", "pageshow"]) {
        const event = new Event(type);
        Object.defineProperty(event, "persisted", { value: true });
        window.dispatchEvent(event);
      }
    },
    afterSse,
    "bfcache",
  );
}

async function verifyRetryAndTab(page, baseURL) {
  let failOnce = true;
  await page.route("**/watchlists?*append=true*", async (route) => {
    if (!failOnce) return route.continue();
    failOnce = false;
    await route.fulfill({ status: 500, contentType: "text/plain", body: "temporary error" });
  });
  await page.goto(`${baseURL}/watchlists`, { waitUntil: "networkidle" });
  await page.locator("#browse-more").scrollIntoViewIfNeeded();
  await page.waitForTimeout(250);
  assert.equal(await page.locator("#browse-more").count(), 1);
  await page.locator("[data-browse-more-link]").click();
  await page.waitForFunction((sel) => document.querySelectorAll(sel).length === 100, cardsSelector);

  const expected = await page.locator(cardsSelector).nth(12).getAttribute("data-watchlist-id");
  await page.locator(cardsSelector).nth(11).locator(".card-info").focus();
  await page.keyboard.press("Tab");
  assert.equal(
    await page.evaluate(
      () => document.activeElement?.closest("[data-watchlist-id]")?.dataset.watchlistId,
    ),
    expected,
  );
}

for (const browserName of (process.env.PLAYWRIGHT_BROWSERS ?? "chromium").split(",")) {
  test(`${browserName}: watchlists infinite scroll, lookahead, retry, and scroll preservation`, async () => {
    const server = await startServer({ watchlists: 120 });
    let browser;
    try {
      browser = await launchPinnedBrowser(browserName);
      const page = await browser.newPage({
        serviceWorkers: "block",
        viewport: { width: 1280, height: 800 },
      });
      await verifyBrowse(page, server.baseURL);
      await verifyRetryAndTab(page, server.baseURL);
    } finally {
      if (browser) await browser.close();
      await stopServer(server.child);
      fs.rmSync(server.temporaryDirectory, { recursive: true, force: true });
    }
  });
}
