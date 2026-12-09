const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { launchPinnedBrowser } = require("../../tools/playwright-browser.cjs");

const root = path.resolve(__dirname, "..");
const watchedScript = fs.readFileSync(path.join(root, "static/watched.js"), "utf8");

function pageMarkup() {
  return `<!doctype html>
    <html lang="en">
      <body>
        <div class="timeline">
          <article data-item-id="9">
            <h3>Pilot</h3>
            <button class="item-status" hx-vals='{"isWatched":true}'></button>
            <button class="item-quiet-watch">Quiet</button>
          </article>
        </div>
      </body>
    </html>`;
}

const browserNames = (process.env.PLAYWRIGHT_BROWSERS ?? "chromium")
  .split(",")
  .map((name) => name.trim())
  .filter(Boolean);

for (const browserName of browserNames) {
  test(`${browserName}: watched status toggles its row optimistically while busy`, async () => {
    const browser = await launchPinnedBrowser(browserName);
    try {
      const page = await browser.newPage();
      try {
        await page.setContent(pageMarkup(), { waitUntil: "load" });
        await page.addScriptTag({ content: watchedScript });
        const state = await page.evaluate(() => {
          const button = document.querySelector(".item-status");
          document.dispatchEvent(
            new CustomEvent("htmx:beforeRequest", {
              bubbles: true,
              detail: { elt: button },
            }),
          );
          return {
            watched: document.querySelector("article").classList.contains("is-watched"),
            pressed: button.getAttribute("aria-pressed"),
            label: button.getAttribute("aria-label"),
            quietHidden: document.querySelector(".item-quiet-watch").hidden,
            busy: document.querySelector(".timeline").getAttribute("aria-busy"),
          };
        });
        assert.deepEqual(state, {
          watched: true,
          pressed: "true",
          label: "Mark Pilot unwatched",
          quietHidden: true,
          busy: "true",
        });
      } finally {
        await page.close();
      }
    } finally {
      await browser.close();
    }
  });
}
