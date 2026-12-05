const { describe, test, before, after } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const { launchPinnedBrowser } = require("../../tools/playwright-browser.cjs");
const { startServer, stopServer } = require("./layout-server.cjs");

const browserNames = (process.env.PLAYWRIGHT_BROWSERS ?? "chromium")
  .split(",")
  .map((name) => name.trim())
  .filter(Boolean);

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

async function waitForController(page, predicate) {
  await page.waitForFunction(predicate, undefined, { timeout: 15_000 });
}

async function waitForActiveWorker(page) {
  await page.waitForFunction(
    async () => {
      const registration = await navigator.serviceWorker.getRegistration();
      return registration?.active?.state === "activated";
    },
    undefined,
    { timeout: 20_000 },
  );
}

async function showWaitingUpdate(page, label) {
  await page.goto(`${server.baseURL}/v2/watchlists`, {
    waitUntil: "networkidle",
    timeout: 60_000,
  });
  await waitForActiveWorker(page);
  await page.reload({ waitUntil: "networkidle" });
  await waitForController(
    page,
    () => navigator.serviceWorker.controller?.scriptURL.endsWith("/v2/sw.js") === true,
  );
  await page.evaluate(async (query) => {
    await navigator.serviceWorker.register(`/v2/sw.js?emulated-update=${query}`, {
      scope: "/v2/",
      updateViaCache: "none",
    });
  }, label);
  await page.locator("#pwa-update").waitFor({ state: "visible", timeout: 15_000 });
}

async function checkRegistration(browser) {
  const page = await browser.newPage();
  try {
    await page.goto(`${server.baseURL}/v2/watchlists`, {
      waitUntil: "networkidle",
      timeout: 60_000,
    });
    assert.equal(
      await page.getAttribute('link[rel="manifest"]', "href"),
      "/v2/manifest.webmanifest",
    );
    const manifest = await page.evaluate(async () => {
      const response = await fetch("/v2/manifest.webmanifest");
      return { type: response.headers.get("content-type"), body: await response.json() };
    });
    assert.match(manifest.type, /application\/manifest\+json/);
    assert.equal(manifest.body.name, "Janus");
    assert.equal(manifest.body.scope, "/v2/");
    assert.equal(manifest.body.start_url, "/v2/");

    await waitForActiveWorker(page);
    const registration = await page.evaluate(async () => {
      const active = await navigator.serviceWorker.getRegistration();
      return { scope: active.scope, scriptURL: active.active.scriptURL };
    });
    assert.equal(registration.scope, `${server.baseURL}/v2/`);
    assert.equal(registration.scriptURL, `${server.baseURL}/v2/sw.js`);
  } finally {
    await page.close();
  }
}

async function checkCacheScope(browser) {
  const page = await browser.newPage();
  try {
    await page.addInitScript(async () => {
      const cache = await caches.open("v1-test-cache");
      await cache.put("/v1-marker", new Response("v1"));
    });
    await page.goto(`${server.baseURL}/v2/watchlists`, {
      waitUntil: "networkidle",
      timeout: 60_000,
    });
    await waitForActiveWorker(page);
    const cached = await page.evaluate(async () => {
      const names = await caches.keys();
      const name = names.find((candidate) => candidate.startsWith("janus-v2-"));
      const keys = name ? await (await caches.open(name)).keys() : [];
      return { names, urls: keys.map((request) => request.url) };
    });
    const appCss = await page.locator('link[rel="stylesheet"]').last().getAttribute("href");
    assert.ok(
      cached.names.some((name) => name.startsWith("janus-v2-")),
      `expected a v2 cache, got ${cached.names.join(", ")}`,
    );
    assert.ok(
      cached.names.includes("v1-test-cache"),
      "v2 activation must leave non-v2 caches alone",
    );
    assert.ok(
      cached.urls.some((url) => url.endsWith(appCss)),
      `expected ${appCss} in the precache`,
    );
    assert.ok(
      !cached.urls.some((url) => url.endsWith("/v2/watchlists")),
      "pages must not be cached by the service worker",
    );
  } finally {
    await page.close();
  }
}

async function checkUpdateActivation(browser) {
  const page = await browser.newPage();
  try {
    await showWaitingUpdate(page, "activation");
    assert.equal(
      await page.locator("#pwa-update .notification-message").textContent(),
      "Update available",
    );
    await Promise.all([
      page.waitForNavigation({ waitUntil: "domcontentloaded", timeout: 15_000 }),
      page.locator("[data-pwa-update]").click(),
    ]);
    await waitForController(
      page,
      () =>
        navigator.serviceWorker.controller?.scriptURL.includes("emulated-update=activation") ===
        true,
    );
  } finally {
    await page.close();
  }
}

function assertPromptInsideViewport(box, viewport, label) {
  assert.ok(box.x >= 0, `${label}: prompt starts at x=${box.x}`);
  assert.ok(box.y >= 0, `${label}: prompt starts at y=${box.y}`);
  assert.ok(box.x + box.width <= viewport.width, `${label}: prompt right edge`);
  assert.ok(box.y + box.height <= viewport.height, `${label}: prompt bottom edge`);
}

async function checkPromptViewport(browser, viewport) {
  const page = await browser.newPage({ viewport });
  const label = `${viewport.width}x${viewport.height}`;
  try {
    await showWaitingUpdate(page, `${viewport.width}`);
    const box = await page.locator("#pwa-update").boundingBox();
    assertPromptInsideViewport(box, viewport, label);
    const button = await page.locator("[data-pwa-update]").boundingBox();
    assert.ok(button.height >= 32, `${label}: update button height ${button.height}`);
    process.stdout.write(
      `pwa update prompt ${label}: ${Math.round(box.width)}x${Math.round(box.height)} at x=${Math.round(box.x)} y=${Math.round(box.y)}; button ${Math.round(button.width)}x${Math.round(button.height)}\n`,
    );
  } finally {
    await page.close();
  }
}

for (const browserName of browserNames) {
  describe(browserName, () => {
    let browser;

    before(async () => {
      browser = await launchPinnedBrowser(browserName);
    });

    after(async () => {
      if (browser) await browser.close();
    });

    test("v2 registers a v2-scoped worker and installs the manifest", () =>
      checkRegistration(browser));
    test("v2 caches only its versioned static assets", () => checkCacheScope(browser));
    test("v2 prompts for a waiting update and reloads after activating it", () =>
      checkUpdateActivation(browser));
    test("v2 keeps the update prompt inside phone and desktop viewports", async () => {
      await checkPromptViewport(browser, { width: 390, height: 844 });
      await checkPromptViewport(browser, { width: 1280, height: 800 });
    });
  });
}
