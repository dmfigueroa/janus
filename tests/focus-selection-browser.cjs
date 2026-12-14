const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const { launchPinnedBrowser } = require("../tools/playwright-browser.cjs");
const { startServer, stopServer } = require("./layout-server.cjs");

async function assertCompactReel(page, baseURL) {
  await page.goto(`${baseURL}/watchlists/41?query=A%20Show&unwatched=false`);
  const heading = page.locator(".reel-parent");
  assert.equal(await heading.innerText(), "A Show");
  const cards = page.locator(".timeline article");
  assert.equal(await cards.locator(".item-parent:visible").count(), 0);
  for (const width of [320, 390]) {
    await page.setViewportSize({ width, height: 844 });
    const first = await cards.first().boundingBox();
    const second = await cards.nth(1).boundingBox();
    assert.equal(first.y, second.y);
    const handle = await cards.first().locator(".reorder-handle").boundingBox();
    const actions = await cards.first().locator(".item-controls").boundingBox();
    assert.equal(handle.height, actions.height);
    assert.equal(handle.y, actions.y);
    assert.ok(handle.x + handle.width < actions.x);
  }
  await cards.first().locator(".item-actions-trigger").click();
  await cards.first().locator(".item-actions-menu:popover-open").waitFor();
  await page.keyboard.press("Escape");
  await page.locator('watchlist-view [value="index"]').click();
  assert.equal(await heading.isVisible(), false);
  assert.equal(await cards.first().locator(".item-parent").isVisible(), true);
  await page.locator('watchlist-view [value="reel"]').click();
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

async function assertIndexAccordion(page, row) {
  const trigger = row.locator(".index-pick");
  const chevron = row.locator(".index-chevron");
  const panel = row.locator(".index-panel");
  const art = row.locator(".timeline-art");
  const details = row.locator(".index-details");

  assert.equal(await trigger.getAttribute("aria-expanded"), "false");
  assert.equal(await panel.evaluate((element) => element.inert), true);
  assert.equal(await art.isVisible(), false);

  const chevronBefore = await chevron.boundingBox();
  assert.ok(chevronBefore && chevronBefore.width > 0 && chevronBefore.height > 0);

  await trigger.click();
  assert.equal(await trigger.getAttribute("aria-expanded"), "true");
  assert.equal(await panel.evaluate((element) => element.inert), false);
  await art.waitFor({ state: "visible" });
  await panel.evaluate((element) =>
    Promise.all(element.getAnimations().map((animation) => animation.finished)),
  );
  await chevron.evaluate((element) =>
    Promise.all(element.getAnimations().map((animation) => animation.finished)),
  );

  assert.equal(await details.isVisible(), true);
  const detailsText = await details.innerText();
  assert.match(detailsText, /Movie/i);
  assert.match(detailsText, /TMDB/i);
  assert.match(detailsText, /January 1, 2020/i);
  assert.equal(
    await page.evaluate(() => document.body.scrollWidth <= innerWidth),
    true,
    "Expanded index row must not cause horizontal overflow at 390px",
  );

  const chevronExpanded = await chevron.boundingBox();
  assert.ok(
    Math.abs(chevronExpanded.x - chevronBefore.x) <= 0.5 &&
      Math.abs(chevronExpanded.y - chevronBefore.y) <= 0.5,
    `Index chevron shifted on expand: (${chevronBefore.x}, ${chevronBefore.y}) -> (${chevronExpanded.x}, ${chevronExpanded.y})`,
  );

  await page.mouse.click(
    chevronBefore.x + chevronBefore.width / 2,
    chevronBefore.y + chevronBefore.height / 2,
  );
  assert.equal(await trigger.getAttribute("aria-expanded"), "false");
  assert.equal(await panel.evaluate((element) => element.inert), true);
  await art.waitFor({ state: "hidden" });

  const chevronCollapsed = await chevron.boundingBox();
  assert.ok(
    Math.abs(chevronCollapsed.x - chevronBefore.x) <= 0.5 &&
      Math.abs(chevronCollapsed.y - chevronBefore.y) <= 0.5,
    `Index chevron shifted on collapse: (${chevronBefore.x}, ${chevronBefore.y}) -> (${chevronCollapsed.x}, ${chevronCollapsed.y})`,
  );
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
      const index = page
        .locator("watchlist-view")
        .getByRole("button", { name: "Index", exact: true });
      const reel = page
        .locator("watchlist-view")
        .getByRole("button", { name: "Reel", exact: true });
      const row = page.locator('[data-item-id="10024"]');
      const art = row.locator(".timeline-art");
      assert.equal(await index.getAttribute("aria-pressed"), "true");
      await assertIndexAccordion(page, row);
      await reel.click();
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
      assert.equal(
        await page.evaluate(
          () => window.originalRow === document.querySelector('[data-item-id="10012"]'),
        ),
        true,
        "Changing Focus must preserve the existing timeline rows",
      );
      assert.doesNotMatch(await response.text(), /class="timeline"/);
      await page.locator("#reel-detail[open] .dialog-close").click();
      await page.locator("#focus-item-10012").click();
      await page.waitForFunction(
        () => document.querySelector("#focus-item-10012")?.getAttribute("aria-pressed") === "true",
      );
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
      await index.click();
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
      await reel.click();
      assert.equal(await reel.getAttribute("aria-pressed"), "true");
      await index.click();
      assert.equal(await index.getAttribute("aria-pressed"), "true");
    } finally {
      if (browser) await browser.close();
      await stopServer(server.child);
      fs.rmSync(server.temporaryDirectory, { recursive: true, force: true });
    }
  });
}
