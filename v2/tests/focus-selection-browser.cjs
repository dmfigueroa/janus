const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const { launchPinnedBrowser } = require("../../tools/playwright-browser.cjs");
const { startServer, stopServer } = require("./layout-server.cjs");

async function assertFocusSurvivesMutations(page, baseURL) {
  await page.goto(`${baseURL}/watchlists/41?unwatched=false`);
  await page.locator("#focus-item-103").click();
  await page.waitForFunction(() => document.querySelector("#timeline-focus")?.value === "103");
  await page.locator('[data-item-id="102"] .item-status').click();
  await page.waitForFunction(
    () => !document.querySelector('[data-item-id="102"]')?.classList.contains("is-watched"),
  );
  assert.equal(await page.locator("#timeline-focus").inputValue(), "103");
  await page.locator('[data-item-id="103"] .reorder-handle').press("Alt+ArrowUp");
  await page.waitForFunction(
    () => document.querySelector("#reorder-status")?.textContent === "Order saved.",
  );
  assert.equal(await page.locator("#timeline-focus").inputValue(), "103");
}

function focusIsCompact(page) {
  return page.evaluate(() => {
    const focus = document.querySelector(".queue-focus");
    if (!(focus instanceof HTMLElement)) return false;
    return getComputedStyle(focus).boxShadow !== "none";
  });
}

for (const browserName of (process.env.PLAYWRIGHT_BROWSERS ?? "chromium").split(",")) {
  test(`${browserName}: selecting Focus in a 1600-item timeline preserves rows and navigation`, async () => {
    const server = await startServer({ timelineItems: 1600 });
    let browser;
    try {
      browser = await launchPinnedBrowser(browserName);
      const page = await browser.newPage({ viewport: { width: 390, height: 844 } });
      await page.goto(`${server.baseURL}/watchlists/100`);
      await page.waitForSelector(".queue-focus-sticky");
      const supportsScrollState = await page.evaluate(() =>
        CSS.supports("container-type", "scroll-state"),
      );
      await page.evaluate(() => {
        window.originalRow = document.querySelector('[data-item-id="10012"]');
      });
      const responsePromise = page.waitForResponse(
        (response) => response.request().headers()["hx-request"] === "true",
      );
      await page.locator("#focus-item-10024").click();
      const response = await responsePromise;
      await page.waitForFunction(
        () => document.querySelector(".queue-focus h3")?.textContent === "Layout item 1.25",
      );
      await page.waitForFunction(
        () => document.querySelector("#focus-item-10024")?.getAttribute("aria-pressed") === "true",
      );
      assert.equal(
        await page.evaluate(
          () => window.originalRow === document.querySelector('[data-item-id="10012"]'),
        ),
        true,
        "Changing Focus must preserve the existing timeline rows",
      );
      assert.doesNotMatch(await response.text(), /class="timeline"/);
      await page.locator("#focus-item-10012").click();
      await page.waitForFunction(
        () => document.querySelector("#focus-item-10012")?.getAttribute("aria-pressed") === "true",
      );
      assert.equal(await page.locator('.queue-pick[aria-pressed="true"]').count(), 1);
      await page.evaluate(() => scrollTo(0, document.querySelector(".timeline").scrollHeight));
      if (supportsScrollState) {
        await page.waitForFunction(() => {
          const focus = document.querySelector(".queue-focus");
          return focus instanceof HTMLElement && getComputedStyle(focus).boxShadow !== "none";
        });
        assert.equal(await focusIsCompact(page), true);
      } else {
        assert.equal(await focusIsCompact(page), false);
      }
      assert.equal(await page.locator(".queue-watch").isVisible(), true);
      assert.equal(await page.locator(".queue-focus .poster-slot").isVisible(), true);
      await page.evaluate(() => scrollTo(0, 0));
      if (supportsScrollState) {
        await page.waitForFunction(() => {
          const focus = document.querySelector(".queue-focus");
          return focus instanceof HTMLElement && getComputedStyle(focus).boxShadow === "none";
        });
      }
      await page.locator('.bottom-nav a[href="/watchlists"]').click({ timeout: 5000 });
      await page.waitForURL(`${server.baseURL}/watchlists`);
      await assertFocusSurvivesMutations(page, server.baseURL);
    } finally {
      if (browser) await browser.close();
      await stopServer(server.child);
      fs.rmSync(server.temporaryDirectory, { recursive: true, force: true });
    }
  });
}
