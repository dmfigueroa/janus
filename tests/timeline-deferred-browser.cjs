const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const { launchPinnedBrowser } = require("../tools/playwright-browser.cjs");
const { startServer, stopServer } = require("./layout-server.cjs");

for (const browserName of (process.env.PLAYWRIGHT_BROWSERS ?? "chromium").split(",")) {
  test(`${browserName}: keyboard Tab reaches below-the-fold content-visibility year groups`, async () => {
    const server = await startServer({ timelineItems: 60 });
    let browser;
    try {
      browser = await launchPinnedBrowser(browserName);
      const page = await browser.newPage({
        serviceWorkers: "block",
        viewport: { width: 1280, height: 800 },
      });
      await page.goto(`${server.baseURL}/watchlists/100?unwatched=false`);
      const groups = page.locator(".timeline .timeline-year-group");
      assert.ok((await groups.count()) >= 3);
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
