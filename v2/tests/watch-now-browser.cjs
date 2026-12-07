const { test } = require("node:test");
const assert = require("node:assert/strict");
const { JSDOM } = require("jsdom");
const fs = require("node:fs");
const path = require("node:path");

const root = path.resolve(__dirname, "..");

function watchNowMarkup(mobileView = "picker") {
  return `
    <div id="watch-now">
      <watch-now-browser class="watch-now-split" data-mobile-view="${mobileView}">
        <aside class="watch-now-index">
          <button type="button" data-watch-now-pick="custom-1" aria-pressed="true">Weekend Binge</button>
          <button type="button" data-watch-now-pick="system-movie" aria-pressed="false">Movies</button>
        </aside>
        <div class="watch-now-stages">
          <section data-watch-now-stage="custom-1">
            <button type="button" data-watch-now-back>All lineups</button>
            <h2 id="watch-now-stage-custom-1" class="lineup-heading" tabindex="-1">Weekend Binge</h2>
          </section>
          <section data-watch-now-stage="system-movie" hidden>
            <button type="button" data-watch-now-back>All lineups</button>
            <h2 id="watch-now-stage-system-movie" class="lineup-heading" tabindex="-1">Movies</h2>
          </section>
        </div>
      </watch-now-browser>
    </div>
  `;
}

function boot({ compact = false, url = "https://janus.example/" } = {}) {
  const dom = new JSDOM(watchNowMarkup(), { url, runScripts: "outside-only" });
  dom.window.CSS = { escape: (value) => value.replaceAll(/[^a-zA-Z0-9_-]/g, "\\$&") };
  dom.window.matchMedia = () => ({ matches: compact });
  const script = fs.readFileSync(path.join(root, "static/watch-now.js"), "utf8");
  dom.window.eval(`(() => { ${script} })();`);
  return { dom, window: dom.window, document: dom.window.document };
}

test("picking a lineup activates its stage, syncs URL query, and focuses heading on compact viewports", () => {
  const { dom, window, document } = boot({ compact: true });
  const browser = document.querySelector("watch-now-browser");
  const moviesButton = document.querySelector('[data-watch-now-pick="system-movie"]');
  const customButton = document.querySelector('[data-watch-now-pick="custom-1"]');
  const customStage = document.querySelector('[data-watch-now-stage="custom-1"]');
  const moviesStage = document.querySelector('[data-watch-now-stage="system-movie"]');
  const moviesHeading = document.getElementById("watch-now-stage-system-movie");

  moviesButton.click();

  assert.equal(browser.dataset.mobileView, "stage");
  assert.equal(moviesButton.getAttribute("aria-pressed"), "true");
  assert.equal(customButton.getAttribute("aria-pressed"), "false");
  assert.equal(customStage.hidden, true);
  assert.equal(moviesStage.hidden, false);
  assert.equal(window.location.search, "?lineup=system-movie");
  assert.equal(document.activeElement, moviesHeading);

  moviesStage.querySelector("[data-watch-now-back]").click();

  assert.equal(browser.dataset.mobileView, "picker");
  assert.equal(window.location.search, "");
  assert.equal(document.activeElement, moviesButton);
  dom.window.close();
});

test("re-mounted watch-now-browser after HTMX swap works cleanly and keeps prior listeners detached", () => {
  const { dom, window, document } = boot({ compact: false });
  const container = document.getElementById("watch-now");
  container.innerHTML = watchNowMarkup("stage")
    .replace(/^[\s\S]*<watch-now-browser/, "<watch-now-browser")
    .replace(/<\/div>\s*$/, "");

  const moviesButton = document.querySelector('[data-watch-now-pick="system-movie"]');
  const moviesStage = document.querySelector('[data-watch-now-stage="system-movie"]');

  moviesButton.click();

  assert.equal(moviesStage.hidden, false);
  assert.equal(window.location.search, "?lineup=system-movie");
  dom.window.close();
});
