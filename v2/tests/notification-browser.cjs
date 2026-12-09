const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { launchPinnedBrowser } = require("../../tools/playwright-browser.cjs");

const root = path.resolve(__dirname, "..");
const styles = [
  fs.readFileSync(path.join(root, "static/vendor/open-props.min.css"), "utf8"),
  fs.readFileSync(path.join(root, "static/app.css"), "utf8"),
].join("\n");
const notificationScript = fs
  .readFileSync(path.join(root, "static/notification.js"), "utf8")
  .replace(/^export\s+/gm, "");

function pageMarkup() {
  return `<!doctype html>
    <html lang="en">
      <head>
        <meta charset="utf-8" />
        <style>${styles}</style>
      </head>
      <body>
        <div id="notification" class="notification" role="status" aria-live="polite" hidden></div>
      </body>
    </html>`;
}

const browserNames = (process.env.PLAYWRIGHT_BROWSERS ?? "chromium")
  .split(",")
  .map((name) => name.trim())
  .filter(Boolean);

for (const browserName of browserNames) {
  test(`${browserName}: toast dismisses on its css delay, pauses on hover, and maps data-dismiss-ms`, async () => {
    const browser = await launchPinnedBrowser(browserName);
    try {
      const page = await browser.newPage({ viewport: { width: 390, height: 844 } });
      try {
        await page.setContent(pageMarkup(), { waitUntil: "load" });
        await page.addScriptTag({ content: notificationScript });
        const visibility = () =>
          page.evaluate(() => getComputedStyle(document.getElementById("notification")).visibility);

        await page.evaluate(() => showNotification("Saved"));
        assert.equal(await visibility(), "visible");

        const eightSecondDuration = await page.evaluate(() => {
          const notification = document.getElementById("notification");
          notification.innerHTML =
            '<span class="notification-content" data-dismiss-ms="8000">Saved</span>';
          notification.hidden = true;
          notification.hidden = false;
          return getComputedStyle(notification).animationDuration;
        });
        assert.equal(eightSecondDuration, "8s");

        const pausedOnHiddenTab = await page.evaluate(() => {
          const notification = document.getElementById("notification");
          Object.defineProperty(document, "visibilityState", {
            configurable: true,
            get: () => "hidden",
          });
          document.dispatchEvent(new Event("visibilitychange"));
          const paused = notification.classList.contains("is-paused");
          Object.defineProperty(document, "visibilityState", {
            configurable: true,
            get: () => "visible",
          });
          document.dispatchEvent(new Event("visibilitychange"));
          return paused;
        });
        assert.equal(pausedOnHiddenTab, true);
        assert.equal(
          await page.evaluate(() =>
            document.getElementById("notification").classList.contains("is-paused"),
          ),
          false,
        );

        await page.evaluate(() => {
          const notification = document.getElementById("notification");
          notification.innerHTML = "";
          showNotification("Saved");
        });
        await page.waitForTimeout(2000);
        await page.hover("#notification");
        await page.waitForTimeout(4000);
        assert.equal(await visibility(), "visible", "hovering pauses the dismiss animation");

        await page.mouse.move(0, 0);
        await page.waitForFunction(
          () => getComputedStyle(document.getElementById("notification")).visibility === "hidden",
          null,
          { timeout: 6000 },
        );
      } finally {
        await page.close();
      }
    } finally {
      await browser.close();
    }
  });
}
