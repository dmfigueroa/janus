const { describe, test, before, after } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const { launchPinnedBrowser } = require("../../tools/playwright-browser.cjs");
const { startServer, stopServer } = require("./layout-server.cjs");

const tolerance = 0.5;
const viewports = [
  { width: 390, height: 844 },
  { width: 1280, height: 800 },
];

function assertWithin(actual, expected, label) {
  assert.ok(
    Math.abs(actual - expected) <= tolerance,
    `${label}: shifted from ${expected} to ${actual} (${(actual - expected).toFixed(2)}px)`,
  );
}

async function openPage(browser, url, viewport) {
  const page = await browser.newPage({ viewport, reducedMotion: "reduce" });
  await page.addInitScript(() => {
    window.__cls = 0;
    new PerformanceObserver((list) => {
      for (const entry of list.getEntries()) {
        if (!entry.hadRecentInput) window.__cls += entry.value;
      }
    }).observe({ type: "layout-shift", buffered: true });
  });
  await page.goto(url, { waitUntil: "networkidle", timeout: 60_000 });
  return page;
}

async function assertBusyButtonsStayStable(page, formId, cancelSelector, submitSelector, label) {
  const cancelBefore = await page.locator(cancelSelector).boundingBox();
  const submitBefore = await page.locator(submitSelector).boundingBox();
  await page.evaluate((id) => document.getElementById(id).classList.add("htmx-request"), formId);
  const cancelBusy = await page.locator(cancelSelector).boundingBox();
  const submitBusy = await page.locator(submitSelector).boundingBox();
  assertWithin(submitBusy.width, submitBefore.width, `${label} submit width`);
  assertWithin(cancelBusy.x, cancelBefore.x, `${label} cancel x`);
}

async function checkWatchlistsSearch(page, label) {
  const inputBefore = await page.locator("#query").boundingBox();
  const browseBefore = await page.locator("#watchlist-browse").boundingBox();
  let releaseResponse;
  const holdResponse = new Promise((resolve) => {
    releaseResponse = resolve;
  });
  await page.route("**/watchlists?*", async (route) => {
    await holdResponse;
    await route.continue();
  });
  await page.fill("#query", "Layout list 1");
  await page.waitForSelector("#browse-indicator.htmx-request", { state: "visible" });
  const inputDuring = await page.locator("#query").boundingBox();
  const browseDuring = await page.locator("#watchlist-browse").boundingBox();
  releaseResponse();
  await page.waitForFunction(
    () => !document.getElementById("browse-indicator")?.classList.contains("htmx-request"),
  );
  const cls = await page.evaluate(() => window.__cls);
  assertWithin(inputDuring.width, inputBefore.width, `${label} #query width`);
  assertWithin(browseDuring.y, browseBefore.y, `${label} #watchlist-browse y`);
  assert.equal(cls, 0, `${label} unexpected CLS ${cls}`);
}

async function checkSearchSubmit(page, label) {
  const inputBefore = await page.locator("#search-query").boundingBox();
  const buttonBefore = await page.locator("#search-form button[type='submit']").boundingBox();
  await page.evaluate(() => {
    document.getElementById("search-indicator").classList.add("htmx-request");
  });
  const inputDuring = await page.locator("#search-query").boundingBox();
  const buttonDuring = await page.locator("#search-form button[type='submit']").boundingBox();
  assertWithin(buttonDuring.width, buttonBefore.width, `${label} /search submit width`);
  assertWithin(inputDuring.width, inputBefore.width, `${label} /search input width`);
}

async function checkDetailAndDialogs(page, baseURL, label) {
  const articleBefore = await page.locator(".timeline article").first().boundingBox();
  await page.evaluate(() => {
    document.getElementById("reorder-status").textContent = "Saving order…";
  });
  const articleDuring = await page.locator(".timeline article").first().boundingBox();
  assertWithin(articleDuring.y, articleBefore.y, `${label} #reorder-status article y`);

  await page.click("[data-watchlist-actions-trigger]");
  await page.click("[data-watchlist-delete-open]");
  await page.waitForSelector("#watchlist-delete-dialog[open]");
  const confirmBefore = await page.locator("#watchlist-delete-confirm").boundingBox();
  const dialogBefore = await page.locator("#watchlist-delete-dialog").boundingBox();
  await page.evaluate(() => {
    document.querySelector("[data-watchlist-delete-copy-status]").textContent =
      "Watchlist name copied";
  });
  const confirmAfter = await page.locator("#watchlist-delete-confirm").boundingBox();
  const dialogAfter = await page.locator("#watchlist-delete-dialog").boundingBox();
  assertWithin(confirmAfter.y, confirmBefore.y, `${label} delete copy confirm y`);
  assertWithin(dialogAfter.height, dialogBefore.height, `${label} delete copy dialog height`);
  await assertBusyButtonsStayStable(
    page,
    "watchlist-delete-form",
    "[data-watchlist-delete-cancel]",
    "[data-watchlist-delete-submit]",
    `${label} delete dialog`,
  );

  await page.goto(`${baseURL}/watchlists/100`, { waitUntil: "networkidle" });
  await page.locator("article:not(.is-watched) [data-item-actions-trigger]").first().click();
  await page.locator(".item-actions-menu:popover-open [data-item-move-open]").first().click();
  await page.waitForSelector("#item-move-dialog[open]");
  await assertBusyButtonsStayStable(
    page,
    "item-move-form",
    "#item-move-form .button-secondary",
    "#item-move-form .button-primary",
    `${label} item move dialog`,
  );
  const placeholder = await page.locator(".item-move-poster-placeholder").boundingBox();
  assert.ok(placeholder.width > 0 && placeholder.height > 0, `${label} move poster slot reserved`);

  await page.goto(`${baseURL}/watchlists/100`, { waitUntil: "networkidle" });
  await page.locator("article:not(.is-watched) [data-item-actions-trigger]").first().click();
  await page.locator(".item-actions-menu:popover-open [data-item-edit-open]").first().click();
  await page.waitForSelector("#item-edit-dialog[open]");
  const dateBefore = await page.locator("#item-edit-release-date").boundingBox();
  await page.click("[data-clear-release-date]");
  const dateAfter = await page.locator("#item-edit-release-date").boundingBox();
  assertWithin(dateAfter.width, dateBefore.width, `${label} release date input width`);
}

async function checkLineupDialog(page, label) {
  await page.click("[data-lineup-editor-open='create']");
  await page.waitForSelector("#lineup-editor-dialog[open]");
  const dialogBefore = await page.locator("#lineup-editor-dialog").boundingBox();
  await page.locator(".lineup-choice").first().click();
  const dialogAfter = await page.locator("#lineup-editor-dialog").boundingBox();
  assertWithin(dialogAfter.height, dialogBefore.height, `${label} lineup choice height`);
  await assertBusyButtonsStayStable(
    page,
    "lineup-editor-form",
    "[data-lineup-editor-cancel]",
    "[data-lineup-editor-submit]",
    `${label} lineup editor dialog`,
  );
}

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

const browserNames = (process.env.PLAYWRIGHT_BROWSERS ?? "chromium")
  .split(",")
  .map((name) => name.trim())
  .filter(Boolean);

for (const browserName of browserNames) {
  describe(`${browserName}: layout stability`, () => {
    let browser;

    before(async () => {
      browser = await launchPinnedBrowser(browserName);
    });

    after(async () => {
      if (browser) await browser.close();
    });

    for (const viewport of viewports) {
      const label = `${viewport.width}x${viewport.height}`;
      test(`in-flight indicators, statuses, and dialogs do not shift layout at ${label}`, async () => {
        const watchlistsPage = await openPage(browser, `${server.baseURL}/watchlists`, viewport);
        try {
          await checkWatchlistsSearch(watchlistsPage, label);
        } finally {
          await watchlistsPage.close();
        }
        const searchPage = await openPage(browser, `${server.baseURL}/search`, viewport);
        try {
          await checkSearchSubmit(searchPage, label);
        } finally {
          await searchPage.close();
        }
        const detailPage = await openPage(browser, `${server.baseURL}/watchlists/100`, viewport);
        try {
          await checkDetailAndDialogs(detailPage, server.baseURL, label);
        } finally {
          await detailPage.close();
        }
        const rotationsPage = await openPage(browser, `${server.baseURL}/rotations`, viewport);
        try {
          await checkLineupDialog(rotationsPage, label);
        } finally {
          await rotationsPage.close();
        }
      });
    }
  });
}
