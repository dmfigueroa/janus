const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const { launchPinnedBrowser } = require("../tools/playwright-browser.cjs");
const { startServer, stopServer } = require("./layout-server.cjs");

async function switchView(page, view) {
  const response = page.waitForResponse((entry) => entry.url().endsWith("/view"));
  await page.locator(`watchlist-view [value="${view}"]`).click();
  assert.equal((await response).status(), 200);
  await page.locator(`.timeline[data-view="${view}"]`).waitFor();
}

async function assertCompactReel(page, baseURL) {
  await page.goto(`${baseURL}/watchlists/41?query=A%20Show&unwatched=false`);
  const heading = page.locator(".reel-parent");
  assert.equal(await heading.innerText(), "A Show");
  const cards = page.locator(".timeline article");
  assert.equal(await cards.locator(".item-parent:visible").count(), 0);
  for (const width of [320, 390]) {
    await page.setViewportSize({ width, height: 844 });
    const [first, second, handle, actions] = await Promise.all([
      cards.first().boundingBox(),
      cards.nth(1).boundingBox(),
      cards.first().locator(".reorder-handle").boundingBox(),
      cards.first().locator(".item-controls").boundingBox(),
    ]);
    assert.equal(first.y, second.y);
    assert.equal(handle.height, actions.height);
    assert.equal(handle.y, actions.y);
    assert.ok(handle.x + handle.width < actions.x);
  }
  await cards.first().locator(".item-actions-trigger").click();
  await cards.first().locator(".item-actions-menu:popover-open").waitFor();
  await page.keyboard.press("Escape");
  await switchView(page, "index");
  assert.equal(await heading.isVisible(), false);
  assert.equal(await cards.first().locator(".item-parent").isVisible(), true);
  await switchView(page, "reel");
}

async function assertFocusSurvivesMutations(page, baseURL) {
  await page.route("**/poster.jpg", (route) =>
    route.fulfill({ path: "static/favicon.png", contentType: "image/png" }),
  );
  await page.goto(`${baseURL}/watchlists/41?unwatched=false`);
  await page.waitForFunction(
    () => document.querySelector('[data-item-id="103"] .timeline-art img')?.naturalWidth > 0,
  );
  await page.locator("#focus-item-103").click();
  await page.locator("#reel-detail[open] .dialog-close").click();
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

function assertNear(actual, expected, tolerance, label) {
  assert.ok(Math.abs(actual - expected) <= tolerance, `${label}: ${actual} vs ${expected}`);
}

function finishAnimations(locator) {
  return locator.evaluate((element) =>
    Promise.all(element.getAnimations({ subtree: true }).map((animation) => animation.finished)),
  );
}

async function assertIndexAccordion(page, row) {
  const accordion = row.locator("details.index-accordion");
  const trigger = row.locator("summary.index-pick");
  const chevron = row.locator(".index-chevron");
  const controls = row.locator(".item-controls");
  const art = row.locator(".timeline-art");
  const details = row.locator(".index-details");

  assert.equal(await accordion.evaluate((element) => element.open), false);
  assert.equal(await art.isVisible(), false);
  const [summaryBefore, chevronBefore, controlsBefore] = await Promise.all([
    trigger.boundingBox(),
    chevron.boundingBox(),
    controls.boundingBox(),
  ]);
  const summaryMidY = summaryBefore.y + summaryBefore.height / 2;
  assertNear(chevronBefore.y + chevronBefore.height / 2, summaryMidY, 1, "chevron vertical center");
  assertNear(
    controlsBefore.y + controlsBefore.height / 2,
    summaryMidY,
    1,
    "controls vertical center",
  );

  await trigger.click();
  assert.equal(await accordion.evaluate((element) => element.open), true);
  await art.waitFor({ state: "visible" });
  await finishAnimations(accordion);
  assert.equal(await details.isVisible(), true);
  assert.match(await details.innerText(), /Movie[\s\S]*January 1, 2020[\s\S]*TMDB/i);
  assert.equal(await page.evaluate(() => document.body.scrollWidth <= innerWidth), true);

  const [chevronExpanded, controlsExpanded] = await Promise.all([
    chevron.boundingBox(),
    controls.boundingBox(),
  ]);
  assertNear(chevronExpanded.x, chevronBefore.x, 0.5, "chevron x on expand");
  assertNear(chevronExpanded.y, chevronBefore.y, 0.5, "chevron y on expand");
  assertNear(controlsExpanded.y, controlsBefore.y, 0.5, "controls y on expand");

  await page.mouse.click(
    chevronBefore.x + chevronBefore.width / 2,
    chevronBefore.y + chevronBefore.height / 2,
  );
  assert.equal(await accordion.evaluate((element) => element.open), false);
  await art.waitFor({ state: "hidden" });
  await finishAnimations(accordion);
  const chevronCollapsed = await chevron.boundingBox();
  assertNear(chevronCollapsed.x, chevronBefore.x, 0.5, "chevron x on collapse");
  assertNear(chevronCollapsed.y, chevronBefore.y, 0.5, "chevron y on collapse");
}

for (const browserName of (process.env.PLAYWRIGHT_BROWSERS ?? "chromium").split(",")) {
  test(`${browserName}: Index and Reel share a 1600-item timeline and remember the view across lists`, async () => {
    const server = await startServer({ timelineItems: 1600 });
    let browser;
    try {
      browser = await launchPinnedBrowser(browserName);
      const page = await browser.newPage({
        serviceWorkers: "block",
        viewport: { width: 390, height: 844 },
      });
      await page.goto(`${server.baseURL}/watchlists/100`);
      const index = page.locator('watchlist-view [value="index"]');
      const reel = page.locator('watchlist-view [value="reel"]');
      const row = page.locator('[data-item-id="10024"]');
      const art = row.locator(".timeline-art");
      assert.equal(await index.getAttribute("aria-pressed"), "true");
      await assertIndexAccordion(page, row);
      await switchView(page, "reel");
      assert.equal(await art.isVisible(), true);
      await page.reload();
      assert.equal(await reel.getAttribute("aria-pressed"), "true");
      assert.equal(await page.evaluate(() => document.body.scrollWidth <= innerWidth), true);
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
      const sameRow = await page.evaluate(
        () => window.originalRow === document.querySelector('[data-item-id="10012"]'),
      );
      assert.equal(sameRow, true, "Changing Focus must preserve the existing timeline rows");
      assert.doesNotMatch(await response.text(), /class="timeline"/);
      await page.locator("#reel-detail[open] .dialog-close").click();
      await page.locator("#focus-item-10012").click();
      await page.locator('#focus-item-10012[aria-pressed="true"]').waitFor();
      assert.equal(await page.locator('.queue-pick[aria-pressed="true"]').count(), 1);
      await page.locator("#reel-detail[open]").waitFor();
      await page.keyboard.press("Escape");
      await page.fill("#query", "Layout item 1.25");
      await page.waitForURL(/query=Layout/);
      assert.equal(await reel.getAttribute("aria-pressed"), "true");
      assert.equal(await art.isVisible(), true);
      await page.locator('.bottom-nav a[href="/watchlists"]').click({ timeout: 5000 });
      await page.waitForURL(`${server.baseURL}/watchlists`);
      await assertCompactReel(page, server.baseURL);
      await page.setViewportSize({ width: 1280, height: 800 });
      await assertFocusSurvivesMutations(page, server.baseURL);
      await page.locator("#focus-item-103").click();
      await page.locator("#reel-detail[open] .queue-watch").click();
      await page.locator('[data-item-id="103"].is-watched').waitFor();
      assert.equal(await page.locator("#reel-detail").isVisible(), false);
      await switchView(page, "index");
      await page.reload();
      assert.equal(await index.getAttribute("aria-pressed"), "true");
      await page.addInitScript(() => {
        Object.defineProperty(window, "localStorage", {
          get() {
            throw new DOMException("Storage blocked", "SecurityError");
          },
        });
      });
      await page.reload();
      await switchView(page, "reel");
      assert.equal(await reel.getAttribute("aria-pressed"), "true");
      await switchView(page, "index");
      assert.equal(await index.getAttribute("aria-pressed"), "true");
    } finally {
      if (browser) await browser.close();
      await stopServer(server.child);
      fs.rmSync(server.temporaryDirectory, { recursive: true, force: true });
    }
  });
}
