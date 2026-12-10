const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { JSDOM } = require("jsdom");
const { patchHtmlDialogElement } = require("./jsdom-polyfills.cjs");
const { pageEvents, source: moduleSource } = require("./dialog-browser-modules.cjs");

const root = path.resolve(__dirname, "..");
const readStatic = (rel) => fs.readFileSync(path.join(root, rel), "utf8");

test("toast lifecycle uses OOB outerHTML swaps and CSS animation pause on hover and focus", () => {
  const template = fs.readFileSync(path.join(root, "templates/notification-oob.html"), "utf8");
  const css = readStatic("static/app.css");
  assert.ok(template.includes('hx-swap-oob="outerHTML"'));
  assert.ok(template.includes("has-undo"));
  assert.ok(css.includes("@keyframes notification-lifecycle"));
  assert.ok(css.includes("#notification:hover,\n#notification:focus-within"));
  assert.ok(css.includes("animation-play-state: paused;"));
});

test("mobile focus card collapses via IntersectionObserver sentinel without FLIP morph JS", () => {
  const dom = new JSDOM(
    `<!doctype html><html><body>
      <main class="watchlist">
        <form class="watchlist-toolbar"></form>
        <div class="watchlist-queue">
          <div id="queue-focus">
            <div class="queue-focus-sentinel"></div>
            <watchlist-focus-card><aside class="queue-focus"></aside></watchlist-focus-card>
          </div>
        </div>
      </main>
    </body></html>`,
    { url: "https://janus.example/watchlists/1", runScripts: "outside-only" },
  );
  const { window } = dom;
  let observerCallback = null;
  window.matchMedia = () => ({ matches: true });
  window.IntersectionObserver = class {
    constructor(callback) {
      observerCallback = callback;
    }
    observe() {}
    disconnect() {}
  };
  window.document.querySelector(".watchlist-toolbar").getBoundingClientRect = () => ({
    height: 64,
  });
  window.document.querySelector("watchlist-focus-card").getBoundingClientRect = () => ({
    height: 140,
  });
  window.eval(readStatic("static/watchlist-focus-card.js"));

  const card = window.document.querySelector("watchlist-focus-card");
  assert.equal(card.hasAttribute("data-collapsed"), false);
  observerCallback([{ isIntersecting: false, boundingClientRect: { top: 40 } }]);
  assert.equal(card.hasAttribute("data-collapsed"), true);
  observerCallback([{ isIntersecting: true, boundingClientRect: { top: 80 } }]);
  assert.equal(card.hasAttribute("data-collapsed"), false);
  assert.equal(fs.existsSync(path.join(root, "static/watchlist-focus-morph.js")), false);
  assert.equal(fs.existsSync(path.join(root, "static/watched.js")), false);
  dom.window.close();
});

function pointerEvent(window, type, props) {
  const event = new window.Event(type, { bubbles: true, cancelable: true });
  return Object.assign(event, { pointerId: 1, pointerType: "touch", clientX: 50 }, props);
}

test("mobile search sheet reserves swipe surface, dismisses on downward flick, and ignores desktop", () => {
  const dom = new JSDOM(
    '<!doctype html><html><body><dialog id="search-dialog" class="dialog"><div class="search-sheet-handle" data-sheet-swipe-handle></div><div class="search-detail"><p>Overview</p></div></dialog></body></html>',
    { url: "https://janus.example/search", runScripts: "outside-only" },
  );
  const { window } = dom;
  patchHtmlDialogElement(window);
  let desktop = false;
  window.matchMedia = () => ({ matches: desktop });
  window.eval(`${pageEvents()}\n${moduleSource("static/search-sheet-swipe.js")}`);

  const dialog = window.document.getElementById("search-dialog");
  let scrollHeight = 800;
  Object.defineProperty(dialog, "clientHeight", { configurable: true, value: 800 });
  Object.defineProperty(dialog, "scrollHeight", { configurable: true, get: () => scrollHeight });
  dialog.showModal();
  window.document.dispatchEvent(new window.CustomEvent("htmx:afterSwap", { bubbles: true }));
  assert.equal(dialog.dataset.swipeSurface, "full");

  scrollHeight = 1400;
  dialog.dispatchEvent(new window.Event("scroll"));
  assert.equal(dialog.dataset.swipeSurface, "top");

  dialog.scrollTop = 120;
  dialog.dispatchEvent(new window.Event("scroll"));
  assert.equal(dialog.dataset.swipeSurface, "scrolled");

  const handle = dialog.querySelector("[data-sheet-swipe-handle]");
  handle.dispatchEvent(pointerEvent(window, "pointerdown", { clientY: 20 }));
  dialog.dispatchEvent(pointerEvent(window, "pointermove", { clientY: 180 }));
  dialog.dispatchEvent(pointerEvent(window, "pointerup", { clientY: 180 }));
  assert.equal(dialog.open, false);

  dialog.scrollTop = 0;
  dialog.showModal();
  dialog.dispatchEvent(pointerEvent(window, "pointerdown", { clientY: 100 }));
  dialog.dispatchEvent(pointerEvent(window, "pointermove", { clientY: 60 }));
  dialog.dispatchEvent(pointerEvent(window, "pointerup", { clientY: 60 }));
  assert.equal(dialog.open, true);

  dialog.dispatchEvent(pointerEvent(window, "pointerdown", { clientY: 100 }));
  dialog.dispatchEvent(pointerEvent(window, "pointermove", { clientY: 260 }));
  assert.equal(dialog.style.transform, "translate3d(0, 160px, 0)");
  dialog.dispatchEvent(pointerEvent(window, "pointerup", { clientY: 260 }));
  assert.equal(dialog.open, false);
  assert.equal(dialog.style.transform, "");

  desktop = true;
  dialog.showModal();
  window.dispatchEvent(new window.Event("resize"));
  assert.equal(dialog.hasAttribute("data-swipe-surface"), false);
  dialog.dispatchEvent(pointerEvent(window, "pointerdown", { clientY: 100 }));
  dialog.dispatchEvent(pointerEvent(window, "pointermove", { clientY: 300 }));
  dialog.dispatchEvent(pointerEvent(window, "pointerup", { clientY: 300 }));
  assert.equal(dialog.open, true);
  dom.window.close();
});
