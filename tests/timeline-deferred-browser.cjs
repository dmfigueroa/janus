const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const { launchPinnedBrowser } = require("../tools/playwright-browser.cjs");
const { startServer, stopServer } = require("./layout-server.cjs");

for (const browserName of (process.env.PLAYWRIGHT_BROWSERS ?? "chromium").split(",")) {
  test(`${browserName}: keyboard Tab reaches below-the-fold content-visibility year groups`, async () => {
    const server = await startServer({ timelineItems: 60, itemsPerYear: 16 });
    let browser;
    try {
      browser = await launchPinnedBrowser(browserName);
      const page = await browser.newPage({
        serviceWorkers: "block",
        viewport: { width: 1280, height: 800 },
      });
      await page.goto(`${server.baseURL}/watchlists/100?unwatched=false`);
      const groups = page.locator(".timeline .timeline-year-group");
      assert.ok((await groups.count()) >= 2);
      assert.equal(
        await groups.first().evaluate((element) => element.classList.contains("is-deferred")),
        false,
        "Above-the-fold year group must not use content-visibility: auto",
      );
      const deferredGroup = page.locator(".timeline .timeline-year-group.is-deferred").first();
      assert.equal(await deferredGroup.count(), 1);
      assert.equal(
        await deferredGroup.evaluate((element) => getComputedStyle(element).contentVisibility),
        "auto",
      );
      const lastBeforeDeferred = groups.first().locator("article").last().locator(".item-status");
      await lastBeforeDeferred.focus();
      await page.keyboard.press("Tab");
      const firstDeferredId = await deferredGroup
        .locator("article")
        .first()
        .getAttribute("data-item-id");
      const focusedId = await page.evaluate(
        () => document.activeElement?.closest("article")?.dataset.itemId ?? null,
      );
      assert.equal(
        focusedId,
        firstDeferredId,
        "Tab must enter the first item of a skipped content-visibility: auto year group",
      );
    } finally {
      if (browser) await browser.close();
      await stopServer(server.child);
      fs.rmSync(server.temporaryDirectory, { recursive: true, force: true });
    }
  });
}

for (const browserName of (process.env.PLAYWRIGHT_BROWSERS ?? "chromium").split(",")) {
  test(`${browserName}: scrolling appends release years and search includes unloaded rows`, async () => {
    const server = await startServer({ timelineItems: 145, itemsPerYear: 75 });
    let browser;
    try {
      browser = await launchPinnedBrowser(browserName);
      const page = await browser.newPage({
        serviceWorkers: "block",
        viewport: { width: 390, height: 844 },
      });
      const url = `${server.baseURL}/watchlists/100?unwatched=false`;
      await page.goto(url);
      const rows = page.locator(".timeline article");
      const more = page.locator("#timeline-more");
      const end = page.locator(".timeline-endcap");
      assert.equal(await page.locator("#watchlist-progress").getAttribute("data-total"), "145");
      assert.equal(await more.count(), 1);
      assert.equal(await end.count(), 0);
      assert.equal(await rows.count(), 25);
      assert.equal(await page.locator("#watchlist-progress").getAttribute("data-watched"), "1");
      await page.fill("#query", "Layout item 1.145");
      await page.waitForURL(/query=Layout/);
      await page.locator('[data-item-id="10144"]').waitFor();
      assert.equal(await rows.count(), 1);
      assert.equal(await more.count(), 0);

      await page.goto(url);
      const first = await rows.first().elementHandle();
      await rows.nth(18).evaluate((row) => row.scrollIntoView({ block: "center" }));
      await rows.nth(88).waitFor({ state: "attached" });
      assert.equal(await first.evaluate((element) => element.isConnected), true);
      assert.equal(await more.count(), 1);
      await more.scrollIntoViewIfNeeded();
      await end.waitFor({ state: "attached" });
      assert.equal(await more.count(), 0);
      const ids = await rows.evaluateAll((elements) => elements.map((row) => row.dataset.itemId));
      assert.equal(ids.length, 145);
      assert.equal(new Set(ids).size, 145);
      assert.equal(await page.locator(".timeline-year").count(), 2);
    } finally {
      if (browser) await browser.close();
      await stopServer(server.child);
      fs.rmSync(server.temporaryDirectory, { recursive: true, force: true });
    }
  });
}

for (const browserName of (process.env.PLAYWRIGHT_BROWSERS ?? "chromium").split(",")) {
  test(`${browserName}: appended custom items support keyboard reordering`, async () => {
    const server = await startServer({ timelineItems: 80 });
    let browser;
    try {
      browser = await launchPinnedBrowser(browserName);
      const page = await browser.newPage({
        serviceWorkers: "block",
        viewport: { width: 390, height: 844 },
      });
      await page.goto(`${server.baseURL}/watchlists/100?unwatched=false`);
      assert.equal(await page.evaluate(() => typeof window.Sortable), "undefined");
      await page.locator("[data-watchlist-actions-trigger]").click();
      await page.locator('[data-watchlist-dialog-open="edit"]').click();
      await page.locator('[name="itemOrderMode"][value="custom"]').check();
      await page.locator('#watchlist-form [type="submit"]').click();
      await page.locator("watchlist-reorder:defined").waitFor({ state: "attached" });
      await page.waitForFunction(() => typeof window.Sortable === "function");
      const rows = page.locator("watchlist-reorder article");
      assert.equal(await rows.count(), 25);
      assert.equal(await page.locator("#watchlist-progress").getAttribute("data-watched"), "1");
      await rows.nth(18).evaluate((row) => row.scrollIntoView({ block: "center" }));
      await page.locator(".timeline-endcap").waitFor({ state: "attached" });
      assert.equal(await rows.count(), 80);
      const moved = await rows.nth(26).getAttribute("data-item-id");
      await rows.nth(26).locator(".reorder-handle").press("Alt+ArrowUp");
      await page
        .locator("#reorder-status")
        .filter({ hasText: "Order saved." })
        .waitFor({ state: "attached" });
      assert.equal(await rows.nth(25).getAttribute("data-item-id"), moved);
    } finally {
      if (browser) await browser.close();
      await stopServer(server.child);
      fs.rmSync(server.temporaryDirectory, { recursive: true, force: true });
    }
  });
}
