const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const { launchPinnedBrowser } = require("../tools/playwright-browser.cjs");
const { startServer, stopServer } = require("./layout-server.cjs");

async function assertLazyDetailsAndNoRefetch(page, baseURL) {
  let requests = 0;
  page.on("request", (request) => {
    if (request.url().endsWith("/items/101/details")) requests += 1;
  });
  await page.goto(`${baseURL}/watchlists/41`);
  assert.equal(await page.locator('.timeline[data-view="index"]').count(), 1);
  assert.equal(await page.locator(".timeline .queue-pick").count(), 0);
  assert.equal(await page.locator(".timeline .index-details").count(), 0);

  const row = page.locator('[data-item-id="101"]');
  const accordion = row.locator("details.index-accordion");
  const trigger = row.locator("summary.index-pick");
  assert.equal(await accordion.evaluate((element) => element.open), false);
  assert.equal(await row.locator(".index-details-loading").count(), 1);

  const responsePromise = page.waitForResponse((response) =>
    response.url().endsWith("/items/101/details"),
  );
  await trigger.click();
  assert.equal((await responsePromise).status(), 200);
  await row.locator(".index-details").waitFor({ state: "visible" });
  assert.equal(await row.locator(".index-details-loading").count(), 0);
  assert.equal(requests, 1);

  await trigger.click();
  assert.equal(await accordion.evaluate((element) => element.open), false);
  await trigger.click();
  assert.equal(await accordion.evaluate((element) => element.open), true);
  await page.waitForTimeout(100);
  assert.equal(requests, 1);
}

async function assertRetryAfterTransientFailure(page, baseURL) {
  let attempts = 0;
  await page.route("**/watchlists/41/items/101/details", (route) => {
    attempts += 1;
    if (attempts === 1) {
      return route.fulfill({ status: 500, contentType: "text/plain", body: "transient failure" });
    }
    return route.continue();
  });
  try {
    await page.goto(`${baseURL}/watchlists/41`);
    const row = page.locator('[data-item-id="101"]');
    const trigger = row.locator("summary.index-pick");
    const firstFailure = page.waitForResponse((response) =>
      response.url().endsWith("/items/101/details"),
    );
    await trigger.click();
    assert.equal((await firstFailure).status(), 500);
    await page.locator("#request-error").waitFor({ state: "visible" });
    assert.equal(await row.locator(".index-details-loading").count(), 1);
    assert.equal(await row.locator(".index-details").count(), 0);

    await trigger.click();
    const retryResponse = page.waitForResponse((response) =>
      response.url().endsWith("/items/101/details"),
    );
    await trigger.click();
    assert.equal((await retryResponse).status(), 200);
    await row.locator(".index-details").waitFor({ state: "visible" });
    assert.equal(await row.locator(".index-details-loading").count(), 0);
    assert.equal(attempts, 2);
  } finally {
    await page.unroute("**/watchlists/41/items/101/details");
  }
}

async function assertInitialReelOmitsAccordionMarkup(page) {
  const responsePromise = page.waitForResponse(
    (response) => response.url().endsWith("/view") && response.request().method() === "POST",
  );
  await page.locator('watchlist-view [value="reel"]').click();
  assert.equal((await responsePromise).status(), 200);
  await page.locator('.timeline[data-view="reel"]').waitFor();
  await page.reload();
  assert.equal(await page.locator('.timeline[data-view="reel"]').count(), 1);
  assert.equal(
    await page.locator('watchlist-view [value="reel"]').getAttribute("aria-pressed"),
    "true",
  );
  assert.equal(await page.locator(".timeline details.index-accordion").count(), 0);
  assert.equal(await page.locator(".timeline .index-details").count(), 0);
  assert.ok((await page.locator(".timeline .queue-pick").count()) > 0);
}

for (const browserName of (process.env.PLAYWRIGHT_BROWSERS ?? "chromium").split(",")) {
  test(`${browserName}: Index accordion details lazy-load, retry after failure, and Reel omits accordion markup`, async () => {
    const server = await startServer();
    let browser;
    try {
      browser = await launchPinnedBrowser(browserName);
      const context = await browser.newContext({
        serviceWorkers: "block",
        viewport: { width: 1280, height: 800 },
      });
      const page = await context.newPage();
      await assertLazyDetailsAndNoRefetch(page, server.baseURL);
      await assertRetryAfterTransientFailure(page, server.baseURL);
      await assertInitialReelOmitsAccordionMarkup(page);
    } finally {
      if (browser) await browser.close();
      await stopServer(server.child);
      fs.rmSync(server.temporaryDirectory, { recursive: true, force: true });
    }
  });
}
