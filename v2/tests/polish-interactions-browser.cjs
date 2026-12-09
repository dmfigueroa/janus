const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { JSDOM } = require("jsdom");
const { patchHtmlDialogElement } = require("./jsdom-polyfills.cjs");

const root = path.resolve(__dirname, "..");
const readStatic = (rel) => fs.readFileSync(path.join(root, rel), "utf8");

function evalNotification(window) {
  const source = readStatic("static/notification.js").replace(/^export\s+/gm, "");
  return window.eval(`(() => {\n${source}\nreturn { showNotification };\n})()`);
}

test("toast stays mounted on innerHTML OOB swaps and pauses on a hidden tab", () => {
  const dom = new JSDOM(
    '<!doctype html><html><body><div id="notification" class="notification" role="status" hidden></div></body></html>',
    { url: "https://janus.example/", runScripts: "outside-only" },
  );
  const { window } = dom;
  let hiddenTab = false;
  Object.defineProperty(window.document, "visibilityState", {
    configurable: true,
    get: () => (hiddenTab ? "hidden" : "visible"),
  });
  const { showNotification } = evalNotification(window);
  const notification = window.document.getElementById("notification");

  showNotification("Saved");
  assert.equal(notification.hidden, false);
  assert.equal(notification.textContent, "Saved");

  notification.innerHTML =
    '<span class="notification-content" data-dismiss-ms="8000"><button id="undo">Undo</button></span>';
  notification.dispatchEvent(new window.CustomEvent("htmx:oobAfterSwap", { bubbles: true }));
  assert.equal(notification.hidden, false);

  notification.innerHTML = "";
  notification.dispatchEvent(new window.CustomEvent("htmx:oobAfterSwap", { bubbles: true }));
  assert.equal(notification.hidden, false);

  hiddenTab = true;
  window.document.dispatchEvent(new window.Event("visibilitychange"));
  assert.equal(notification.classList.contains("is-paused"), true);
  hiddenTab = false;
  window.document.dispatchEvent(new window.Event("visibilitychange"));
  assert.equal(notification.classList.contains("is-paused"), false);

  dom.window.close();
});

test("watched status toggles its row optimistically while the request runs", () => {
  const dom = new JSDOM(
    `<!doctype html><html><body>
      <div class="timeline"><article data-item-id="9"><h3>Pilot</h3><button class="item-status" hx-vals='{"isWatched":true}'></button><button class="item-quiet-watch">Quiet</button></article></div>
    </body></html>`,
    { url: "https://janus.example/watchlists/1", runScripts: "outside-only" },
  );
  const { window } = dom;
  window.eval(readStatic("static/watched.js"));
  const button = window.document.querySelector(".item-status");

  window.document.dispatchEvent(
    new window.CustomEvent("htmx:beforeRequest", { bubbles: true, detail: { elt: button } }),
  );
  const article = window.document.querySelector("article");
  assert.equal(article.classList.contains("is-watched"), true);
  assert.equal(button.getAttribute("aria-pressed"), "true");
  assert.equal(button.getAttribute("aria-label"), "Mark Pilot unwatched");
  assert.equal(window.document.querySelector(".item-quiet-watch").hidden, true);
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
  window.eval(readStatic("static/search-sheet-swipe.js"));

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
