const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const { launchPinnedBrowser } = require("../tools/playwright-browser.cjs");
const { startServer, stopServer } = require("./layout-server.cjs");

async function assertLazyExpandAndNoRefetch(page, baseURL) {
  let requests = 0;
  page.on("request", (request) => {
    if (request.url().includes("/watched-run")) requests += 1;
  });
  await page.goto(`${baseURL}/watchlists/41`);
  const run = page.locator("details.watched-run").first();
  assert.equal(await run.evaluate((element) => element.open), false);
  assert.equal(await run.locator("article").count(), 0);
  assert.equal(await run.locator(".watched-run-loading").count(), 1);

  const responsePromise = page.waitForResponse((response) =>
    response.url().includes("/watchlists/41/watched-run"),
  );
  await run.locator("> summary").click();
  const response = await responsePromise;
  assert.equal(response.status(), 200);
  await run.locator('> article[data-item-id="102"]').waitFor({ state: "visible" });
  assert.equal(await run.locator(".watched-run-loading").count(), 0);
  assert.equal(requests, 1);

  await run.locator("> summary").click();
  assert.equal(await run.evaluate((element) => element.open), false);
  await run.locator("> summary").click();
  assert.equal(await run.evaluate((element) => element.open), true);
  await page.waitForTimeout(100);
  assert.equal(requests, 1);
}

async function assertRetryAfterTransientFailure(page, baseURL) {
  let attempts = 0;
  await page.route("**/watchlists/41/watched-run*", (route) => {
    attempts += 1;
    if (attempts === 1) {
      return route.fulfill({ status: 500, contentType: "text/plain", body: "transient failure" });
    }
    return route.continue();
  });
  try {
    await page.goto(`${baseURL}/watchlists/41`);
    const run = page.locator("details.watched-run").first();
    const firstFailure = page.waitForResponse((response) =>
      response.url().includes("/watchlists/41/watched-run"),
    );
    await run.locator("> summary").click();
    assert.equal((await firstFailure).status(), 500);
    await page.locator("#request-error").waitFor({ state: "visible" });
    assert.equal(await run.locator(".watched-run-loading").count(), 1);
    assert.equal(await run.locator("article").count(), 0);

    await run.locator("> summary").click();
    const retryResponse = page.waitForResponse((response) =>
      response.url().includes("/watchlists/41/watched-run"),
    );
    await run.locator("> summary").click();
    assert.equal((await retryResponse).status(), 200);
    await run.locator('> article[data-item-id="102"]').waitFor({ state: "visible" });
    assert.equal(await run.locator(".watched-run-loading").count(), 0);
    assert.equal(attempts, 2);
  } finally {
    await page.unroute("**/watchlists/41/watched-run*");
  }
}

async function assertFocusedWatchedRunOpensEagerly(page, baseURL) {
  let requests = 0;
  const onRequest = (request) => {
    if (request.url().includes("/watched-run")) requests += 1;
  };
  page.on("request", onRequest);
  try {
    await page.goto(`${baseURL}/watchlists/41?focus=102`);
    const run = page.locator("details.watched-run").first();
    assert.equal(await run.evaluate((element) => element.open), true);
    assert.equal(await run.locator('> article[data-item-id="102"]').count(), 1);
    assert.equal(await run.locator(".watched-run-loading").count(), 0);
    await page.waitForTimeout(100);
    assert.equal(requests, 0);
  } finally {
    page.off("request", onRequest);
  }
}

for (const browserName of (process.env.PLAYWRIGHT_BROWSERS ?? "chromium").split(",")) {
  test(`${browserName}: collapsed watched runs lazy-load, retry after failure, and stay open for focused_id`, async () => {
    const server = await startServer();
    let browser;
    try {
      browser = await launchPinnedBrowser(browserName);
      const context = await browser.newContext({
        serviceWorkers: "block",
        viewport: { width: 1280, height: 800 },
      });
      const page = await context.newPage();
      await assertLazyExpandAndNoRefetch(page, server.baseURL);
      await assertRetryAfterTransientFailure(page, server.baseURL);
      await assertFocusedWatchedRunOpensEagerly(page, server.baseURL);
    } finally {
      if (browser) await browser.close();
      await stopServer(server.child);
      fs.rmSync(server.temporaryDirectory, { recursive: true, force: true });
    }
  });
}
