const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const { launchPinnedBrowser } = require("../../tools/playwright-browser.cjs");
const { startServer, stopServer } = require("./layout-server.cjs");

for (const browserName of (process.env.PLAYWRIGHT_BROWSERS ?? "chromium").split(",")) {
  test(`${browserName}: selecting Focus in a 1600-item timeline preserves rows and navigation`, async () => {
    const server = await startServer({ timelineItems: 1600 });
    let browser;
    try {
      browser = await launchPinnedBrowser(browserName);
      const page = await browser.newPage({ viewport: { width: 390, height: 844 } });
      await page.goto(`${server.baseURL}/watchlists/100`);
      await page.waitForFunction(() => customElements.get("watchlist-focus-card"));
      await page.evaluate(() => {
        window.originalRow = document.querySelector('[data-item-id="1001"]');
      });
      const responsePromise = page.waitForResponse(
        (response) => response.request().headers()["hx-request"] === "true",
      );
      await page.locator("#focus-item-1002").click();
      const response = await responsePromise;
      await page.waitForFunction(
        () => document.querySelector(".queue-focus h3")?.textContent === "Layout item 1.3",
      );
      assert.equal(
        await page.evaluate(
          () => window.originalRow === document.querySelector('[data-item-id="1001"]'),
        ),
        true,
        "Changing Focus must preserve the existing timeline rows",
      );
      assert.doesNotMatch(await response.text(), /class="timeline"/);
      await page.locator("#focus-item-1001").click();
      await page.waitForFunction(
        () => document.querySelector("#focus-item-1001")?.getAttribute("aria-pressed") === "true",
      );
      assert.equal(await page.locator('.queue-pick[aria-pressed="true"]').count(), 1);
      await page.locator('.bottom-nav a[href="/watchlists"]').click({ timeout: 5000 });
      await page.waitForURL(`${server.baseURL}/watchlists`);
    } finally {
      if (browser) await browser.close();
      await stopServer(server.child);
      fs.rmSync(server.temporaryDirectory, { recursive: true, force: true });
    }
  });
}
