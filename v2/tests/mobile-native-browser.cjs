const { describe, test, before, after } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const { launchPinnedBrowser } = require("../../tools/playwright-browser.cjs");
const { startServer, stopServer } = require("./layout-server.cjs");

const browserNames = (process.env.PLAYWRIGHT_BROWSERS ?? "chromium")
  .split(",")
  .map((name) => name.trim())
  .filter(Boolean);

const phoneViewport = { width: 390, height: 844 };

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

async function openTouchPage(browser, browserName, route) {
  const contextOptions = { viewport: phoneViewport, hasTouch: true, reducedMotion: "reduce" };
  if (browserName === "chromium") {
    contextOptions.isMobile = true;
  }
  const page = await browser.newPage(contextOptions);
  await page.goto(`${server.baseURL}${route}`, { waitUntil: "networkidle", timeout: 60_000 });
  return page;
}

function measureInputs(page) {
  return page.evaluate(() => {
    const coarse = window.matchMedia("(pointer: coarse)").matches;
    const selector =
      'input:not([type="hidden"]):not([type="checkbox"]):not([type="radio"]), textarea, select';
    const inputs = Array.from(document.querySelectorAll(selector))
      .filter((element) => element.getClientRects().length > 0)
      .map((element) => {
        const style = getComputedStyle(element);
        const box = element.getBoundingClientRect();
        return {
          id: element.id || element.name || element.tagName,
          fontSize: Number.parseFloat(style.fontSize),
          height: box.height,
        };
      });
    return {
      coarse,
      overflow: document.documentElement.scrollWidth - window.innerWidth,
      inputs,
    };
  });
}

function assertNoZoomInputs(result, label) {
  assert.equal(result.overflow, 0, `${label}: horizontal overflow ${result.overflow}px`);
  assert.ok(result.inputs.length > 0, `${label}: expected at least one visible input`);
  if (!result.coarse) return;
  for (const input of result.inputs) {
    assert.ok(
      input.fontSize >= 16,
      `${label}: ${input.id} computed ${input.fontSize}px font-size (< 16px triggers iOS zoom)`,
    );
    assert.ok(
      input.height >= 44,
      `${label}: ${input.id} computed ${input.height}px height (< 44px touch target)`,
    );
  }
}

async function checkDocumentBaseline(browser, browserName) {
  const page = await openTouchPage(browser, browserName, "/watchlists");
  try {
    const snapshot = await page.evaluate(() => {
      const viewport = document.querySelector('meta[name="viewport"]')?.content ?? "";
      const lightTheme = document.querySelector(
        'meta[name="theme-color"][media="(prefers-color-scheme: light)"]',
      )?.content;
      const darkTheme = document.querySelector(
        'meta[name="theme-color"][media="(prefers-color-scheme: dark)"]',
      )?.content;
      const htmlStyle = getComputedStyle(document.documentElement);
      const bodyStyle = getComputedStyle(document.body);
      const navStyle = getComputedStyle(document.querySelector(".nav-item"));
      const buttonStyle = getComputedStyle(document.querySelector(".merge-lists-button"));
      return {
        viewport,
        lightTheme,
        darkTheme,
        overscroll: htmlStyle.overscrollBehavior,
        tapHighlight: htmlStyle.getPropertyValue("-webkit-tap-highlight-color"),
        bodySelect: bodyStyle.userSelect,
        navTouchAction: navStyle.touchAction,
        navSelect: navStyle.userSelect,
        buttonTouchAction: buttonStyle.touchAction,
        buttonSelect: buttonStyle.userSelect,
      };
    });
    assert.match(snapshot.viewport, /viewport-fit=cover/);
    assert.match(snapshot.viewport, /interactive-widget=resizes-content/);
    assert.doesNotMatch(snapshot.viewport, /user-scalable=no|maximum-scale/);
    assert.equal(snapshot.lightTheme, "#ffffff");
    assert.equal(snapshot.darkTheme, "#141218");
    assert.equal(snapshot.overscroll, "none");
    assert.equal(snapshot.tapHighlight, "rgba(0, 0, 0, 0)");
    assert.notEqual(snapshot.bodySelect, "none");
    assert.equal(snapshot.navTouchAction, "manipulation");
    assert.equal(snapshot.navSelect, "none");
    assert.equal(snapshot.buttonTouchAction, "manipulation");
    assert.equal(snapshot.buttonSelect, "none");
  } finally {
    await page.close();
  }
}

async function checkTouchInputsAndDragHandles(browser, browserName) {
  for (const route of ["/watchlists", "/watchlists/100", "/search"]) {
    const page = await openTouchPage(browser, browserName, route);
    try {
      assertNoZoomInputs(await measureInputs(page), route);
      if (route === "/search") {
        const tabsHeight = await page
          .locator(".search-tabs")
          .evaluate((el) => el.getBoundingClientRect().height);
        assert.ok(tabsHeight <= 64, `/search tabs stretched to ${tabsHeight}px`);
      }
    } finally {
      await page.close();
    }
  }

  const rotations = await openTouchPage(browser, browserName, "/rotations");
  try {
    const handleTouchAction = await rotations.evaluate(
      () => getComputedStyle(document.querySelector(".lineup-drag-handle")).touchAction,
    );
    assert.equal(handleTouchAction, "none");
    await rotations.click(".lineup-create-button");
    await rotations.waitForSelector("#lineup-editor-dialog[open]");
    assertNoZoomInputs(await measureInputs(rotations), "/rotations create dialog");
  } finally {
    await rotations.close();
  }
}

for (const browserName of browserNames) {
  describe(`${browserName}: mobile-native invariants`, () => {
    let browser;

    before(async () => {
      browser = await launchPinnedBrowser(browserName);
    });

    after(async () => {
      if (browser) await browser.close();
    });

    test("sets viewport, theme-color, overscroll, tap highlight, touch-action, and selection", () =>
      checkDocumentBaseline(browser, browserName));
    test("keeps touch inputs >= 16px/44px and drag handles on touch-action: none", () =>
      checkTouchInputsAndDragHandles(browser, browserName));
  });
}
