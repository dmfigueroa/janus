const { describe, test, before, after } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const { launchPinnedBrowser } = require("../tools/playwright-browser.cjs");
const { startServer, stopServer } = require("./layout-server.cjs");

const browserNames = (process.env.PLAYWRIGHT_BROWSERS ?? "chromium")
  .split(",")
  .map((name) => name.trim())
  .filter(Boolean);

const phoneViewport = { width: 390, height: 844 };
const longOverview =
  "Long overview sentence for testing vertical scrolling inside the mobile search detail sheet. ".repeat(
    35,
  );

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

async function openTouchSearch(browser, browserName) {
  const options = { viewport: phoneViewport, hasTouch: true, reducedMotion: "reduce" };
  if (browserName === "chromium") options.isMobile = true;
  const page = await browser.newPage(options);
  await page.goto(`${server.baseURL}/search`, { waitUntil: "networkidle", timeout: 60_000 });
  return page;
}

async function openDetailSheet(page, overview) {
  const params = new URLSearchParams({
    provider: "tmdb",
    providerId: "550",
    mediaType: "movie",
    title: "Touch Sheet Test",
    year: "1999",
    overview,
  });
  const response = await page.request.get(`${server.baseURL}/search/detail?${params.toString()}`, {
    headers: { "hx-request": "true" },
  });
  assert.equal(response.status(), 200);
  const markup = await response.text();
  await page.evaluate((html) => {
    const dialog = document.getElementById("search-dialog");
    dialog.innerHTML = html;
    dialog.showModal();
  }, markup);
  await page.waitForSelector("#search-dialog[open]");
}

async function touchDragWithCdp(client, startY, endY, id, holdMs = 0) {
  await client.send("Input.dispatchTouchEvent", {
    type: "touchStart",
    touchPoints: [{ x: 195, y: startY, id }],
  });
  for (let step = 1; step <= 6; step += 1) {
    const y = Math.round(startY + ((endY - startY) * step) / 6);
    await client.send("Input.dispatchTouchEvent", {
      type: "touchMove",
      touchPoints: [{ x: 195, y, id }],
    });
  }
  if (holdMs > 0) await new Promise((resolve) => setTimeout(resolve, holdMs));
  await client.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
}

function readSheetState(page) {
  return page.evaluate(() => {
    const dialog = document.getElementById("search-dialog");
    const handle = dialog.querySelector("[data-sheet-swipe-handle]");
    return {
      open: dialog.open,
      scrollTop: dialog.scrollTop,
      overflows: dialog.scrollHeight > dialog.clientHeight,
      surface: dialog.dataset.swipeSurface,
      dialogTouchAction: getComputedStyle(dialog).touchAction,
      handleTouchAction: getComputedStyle(handle).touchAction,
    };
  });
}

async function checkSheetTouchActionAndSwipe(browser, browserName) {
  const page = await openTouchSearch(browser, browserName);
  try {
    await openDetailSheet(page, longOverview);
    const atTop = await readSheetState(page);
    assert.equal(atTop.overflows, true);
    assert.equal(atTop.handleTouchAction, "none");
    assert.equal(atTop.surface, "top");
    if (browserName === "chromium") assert.equal(atTop.dialogTouchAction, "pan-down");

    if (browserName === "chromium") {
      const client = await page.context().newCDPSession(page);
      // Pause briefly before lift so the drag performs a controlled scroll rather than a ballistic fling.
      await touchDragWithCdp(client, 500, 220, 1, 100);
      await page.waitForFunction(() => document.getElementById("search-dialog")?.scrollTop > 0);
      const afterScroll = await readSheetState(page);
      assert.equal(afterScroll.open, true);
      assert.equal(afterScroll.surface, "scrolled");
      assert.equal(afterScroll.dialogTouchAction, "pan-y");

      await page.evaluate(
        () =>
          new Promise((resolve) => {
            const dialog = document.getElementById("search-dialog");
            dialog.scrollTop = 0;
            dialog.dispatchEvent(new Event("scroll"));
            requestAnimationFrame(() => requestAnimationFrame(resolve));
          }),
      );
      await touchDragWithCdp(client, 180, 420, 2);
      await page.waitForFunction(() => !document.getElementById("search-dialog")?.open);
    }
  } finally {
    await page.close();
  }
}

for (const browserName of browserNames) {
  describe(`${browserName}: search sheet touch-action and swipe`, () => {
    let browser;

    before(async () => {
      browser = await launchPinnedBrowser(browserName);
    });

    after(async () => {
      if (browser) await browser.close();
    });

    test("reserves downward swipe via touch-action while preserving native vertical scroll", () =>
      checkSheetTouchActionAndSwipe(browser, browserName));
  });
}
