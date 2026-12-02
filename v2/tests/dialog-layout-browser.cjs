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

function pageMarkup() {
  return `<!doctype html>
    <html lang="en">
      <head>
        <meta charset="utf-8" />
        <style>${styles}</style>
      </head>
      <body>
        <main class="watchlist" style="min-height: 240rem"></main>
        <watchlist-dialog>
          <dialog
            id="watchlist-dialog"
            class="dialog"
            closedby="any"
            aria-labelledby="watchlist-dialog-title"
            aria-describedby="watchlist-dialog-help"
            data-watchlist-dialog
          >
          <header class="dialog-header">
            <h2 id="watchlist-dialog-title">Edit watchlist</h2>
            <p id="watchlist-dialog-help" class="dialog-help">Update your watchlist details.</p>
          </header>
          <button
            type="button"
            class="dialog-close"
            commandfor="watchlist-dialog"
            command="request-close"
            data-watchlist-dialog-close
            aria-label="Close dialog"
          >
            <svg aria-hidden="true" viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round">
              <line x1="6" y1="6" x2="18" y2="18"></line>
              <line x1="18" y1="6" x2="6" y2="18"></line>
            </svg>
          </button>
          <form
            id="watchlist-form"
            class="dialog-form"
            method="post"
            action="/v2/watchlists/41"
            hx-post="/v2/watchlists/41"
            hx-target="#watchlist-form"
            hx-swap="outerHTML"
            hx-disabled-elt="#watchlist-dialog button"
            hx-indicator="#watchlist-form-pending"
          >
            <input type="hidden" name="watchlistId" value="41" />
            <fieldset class="dialog-fields">
              <legend class="visually-hidden">Edit watchlist</legend>
              <div class="form-field">
                <label for="watchlist-name">Name</label>
                <input id="watchlist-name" name="name" type="text" value="Marvel Cinematic Universe" placeholder="e.g., Marvel Cinematic Universe" autocomplete="off" required autofocus />
              </div>
              <div class="form-field">
                <label for="watchlist-description">Description</label>
                <textarea id="watchlist-description" name="description" placeholder="Optional description..." rows="2">Every MCU film in release order.</textarea>
              </div>
              <div class="form-field order-field" role="group" aria-labelledby="watchlist-order-label">
                <span id="watchlist-order-label" class="field-label">Order</span>
                <div class="order-options">
                  <label>
                    <input type="radio" name="itemOrderMode" value="release" checked />
                    Release order
                  </label>
                  <label>
                    <input type="radio" name="itemOrderMode" value="custom" />
                    Custom order
                  </label>
                </div>
              </div>
            </fieldset>
            <footer class="dialog-footer">
              <span id="watchlist-form-pending" class="htmx-indicator" role="status">Saving…</span>
              <button type="button" class="button-secondary" commandfor="watchlist-dialog" command="request-close" data-watchlist-dialog-close>Cancel</button>
              <button type="submit" class="button-primary">Save changes</button>
            </footer>
          </form>
        </dialog>
        </watchlist-dialog>
      </body>
    </html>`;
}

function dialogIsSettled() {
  const dialog = document.getElementById("watchlist-dialog");
  if (!dialog || !dialog.open) return false;
  return Number.parseFloat(getComputedStyle(dialog).opacity) === 1;
}

function dialogBounds(page) {
  return page.locator("#watchlist-dialog").evaluate((dialog) => {
    const rect = dialog.getBoundingClientRect();
    return {
      top: rect.top,
      right: rect.right,
      bottom: rect.bottom,
      left: rect.left,
      viewportWidth: window.innerWidth,
      viewportHeight: window.innerHeight,
    };
  });
}

const browserNames = (process.env.PLAYWRIGHT_BROWSERS ?? "chromium")
  .split(",")
  .map((name) => name.trim())
  .filter(Boolean);

for (const browserName of browserNames) {
  test(`${browserName}: the dialog stays centered in the viewport after scrolling`, async () => {
    const browser = await launchPinnedBrowser(browserName);
    try {
      for (const viewport of [
        { width: 1280, height: 900 },
        { width: 390, height: 844 },
      ]) {
        const page = await browser.newPage({ viewport });
        try {
          await page.setContent(pageMarkup(), { waitUntil: "load" });
          await page.evaluate(() => window.scrollTo(0, 700));
          assert.equal(await page.evaluate(() => window.scrollY), 700);
          await page.evaluate(() => document.getElementById("watchlist-dialog").showModal());
          await page.waitForFunction(dialogIsSettled);
          assert.equal(
            await page.evaluate(() => window.scrollY),
            700,
            "opening the dialog must not scroll the document",
          );
          const bounds = await dialogBounds(page);
          assert.ok(bounds.top >= 0, JSON.stringify(bounds));
          assert.ok(bounds.left >= 0, JSON.stringify(bounds));
          assert.ok(bounds.right <= bounds.viewportWidth, JSON.stringify(bounds));
          assert.ok(bounds.bottom <= bounds.viewportHeight, JSON.stringify(bounds));
        } finally {
          await page.close();
        }
      }
    } finally {
      await browser.close();
    }
  });
}
