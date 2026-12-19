const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const { launchPinnedBrowser } = require("../tools/playwright-browser.cjs");
const { stopServer } = require("./layout-server.cjs");
const { startInfiniteServer } = require("./browse-infinite-scroll-server.cjs");

async function verifyRefreshPreservesDepth(page, trigger, previousScroll, label) {
  const hit = page.waitForResponse((response) => response.url().includes("/watchlists?loaded="));
  await page.evaluate(trigger);
  await hit;
  await page.waitForFunction(
    () =>
      document.querySelectorAll("#watchlist-grid .watchlist-card[data-watchlist-id]").length >= 99,
  );
  const nextScroll = await page.evaluate(() => window.scrollY);
  assert.ok(
    Math.abs(nextScroll - previousScroll) < 80,
    `${label} scroll drifted: ${previousScroll} -> ${nextScroll}`,
  );
  return nextScroll;
}

async function verifyInfiniteScroll(page, baseURL) {
  await page.goto(`${baseURL}/watchlists`, { waitUntil: "networkidle" });
  const lifecycleBox = await page.locator("#watchlist-lifecycle-sections").boundingBox();
  const gridBox = await page.locator("#watchlist-grid").boundingBox();
  assert.ok(lifecycleBox.y + lifecycleBox.height <= gridBox.y + 1, "lifecycle sections above grid");
  assert.equal(
    await page.locator("#watchlist-grid .watchlist-card[data-watchlist-id]").count(),
    50,
  );
  assert.equal(await page.locator("#browse-more").count(), 1);
  assert.equal(await page.locator(".pagination").count(), 0);
  const visibility = await page.evaluate(() => {
    const cards = [
      ...document.querySelectorAll("#watchlist-grid .watchlist-card[data-watchlist-id]"),
    ];
    return [
      getComputedStyle(cards[0]).contentVisibility,
      getComputedStyle(cards[12]).contentVisibility,
    ];
  });
  assert.deepEqual(visibility, ["visible", "auto"]);

  const firstCard = await page.locator("#watchlist-card-1-browse").elementHandle();
  await page.locator("#watchlist-card-45-browse").scrollIntoViewIfNeeded();
  await page.locator("#watchlist-card-100-browse").waitFor({ state: "attached" });
  assert.equal(await firstCard.evaluate((element) => element.isConnected), true);
  assert.equal(await page.locator("#browse-loaded").inputValue(), "100");

  await page.locator("#watchlist-card-75-browse").scrollIntoViewIfNeeded();
  const scrollBeforeWatch = await page.evaluate(() => window.scrollY);
  assert.ok(scrollBeforeWatch > 1000, `expected deep scroll, got ${scrollBeforeWatch}`);
  await page.locator("#watchlist-card-75-browse .card-rotation-button.is-watch").click();
  await page.locator("#watchlist-card-75-browse").waitFor({ state: "detached" });
  assert.equal(await firstCard.evaluate((element) => element.isConnected), true);
  const scrollAfterWatch = await page.evaluate(() => window.scrollY);
  assert.ok(
    Math.abs(scrollAfterWatch - scrollBeforeWatch) < 50,
    `scroll drifted: ${scrollBeforeWatch} -> ${scrollAfterWatch}`,
  );

  const scrollAfterSse = await verifyRefreshPreservesDepth(
    page,
    () =>
      document.body.dispatchEvent(
        new CustomEvent("live-invalidate", { bubbles: true, detail: { full: true } }),
      ),
    scrollAfterWatch,
    "live-invalidate",
  );
  await verifyRefreshPreservesDepth(
    page,
    () => {
      const dispatch = (type) => {
        const event = new Event(type);
        Object.defineProperty(event, "persisted", { value: true });
        window.dispatchEvent(event);
      };
      dispatch("pagehide");
      dispatch("pageshow");
    },
    scrollAfterSse,
    "bfcache",
  );
}

async function verifyRetryableFallbackAndKeyboard(page, baseURL) {
  let failOnce = true;
  await page.route("**/watchlists?*append=true*", async (route) => {
    if (failOnce) {
      failOnce = false;
      await route.fulfill({ status: 500, contentType: "text/plain", body: "temporary error" });
      return;
    }
    await route.continue();
  });
  await page.goto(`${baseURL}/watchlists`, { waitUntil: "networkidle" });
  await page.locator("#browse-more").scrollIntoViewIfNeeded();
  await page.waitForTimeout(250);
  assert.equal(await page.locator("#browse-more").count(), 1);
  assert.equal(
    await page.locator("#watchlist-grid .watchlist-card[data-watchlist-id]").count(),
    50,
  );
  await page.locator("[data-browse-more-link]").click();
  await page.locator("#watchlist-card-100-browse").waitFor({ state: "attached" });
  assert.equal(
    await page.locator("#watchlist-grid .watchlist-card[data-watchlist-id]").count(),
    100,
  );

  await page.locator("#watchlist-card-12-browse .card-info").focus();
  await page.keyboard.press("Tab");
  const focusedId = await page.evaluate(
    () => document.activeElement?.closest("[data-watchlist-id]")?.dataset.watchlistId ?? null,
  );
  assert.equal(focusedId, "13");
}

for (const browserName of (process.env.PLAYWRIGHT_BROWSERS ?? "chromium").split(",")) {
  test(`${browserName}: watchlists infinite scroll, lookahead, retry, and scroll preservation`, async () => {
    const server = await startInfiniteServer(120);
    let browser;
    try {
      browser = await launchPinnedBrowser(browserName);
      const page = await browser.newPage({
        serviceWorkers: "block",
        viewport: { width: 1280, height: 800 },
      });
      await verifyInfiniteScroll(page, server.baseURL);
      await verifyRetryableFallbackAndKeyboard(page, server.baseURL);
    } finally {
      if (browser) await browser.close();
      await stopServer(server.child);
      fs.rmSync(server.temporaryDirectory, { recursive: true, force: true });
    }
  });
}
