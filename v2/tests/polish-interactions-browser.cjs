const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { JSDOM } = require("jsdom");
const { patchHtmlDialogElement } = require("./jsdom-polyfills.cjs");

const root = path.resolve(__dirname, "..");
const readStatic = (rel) => fs.readFileSync(path.join(root, rel), "utf8");

function captureTimers(window) {
  const scheduled = [];
  window.setTimeout = (callback, delay) => {
    const entry = { callback, delay, cleared: false };
    scheduled.push(entry);
    return scheduled.length;
  };
  window.clearTimeout = (id) => {
    const entry = scheduled[id - 1];
    if (entry) entry.cleared = true;
  };
  return scheduled;
}

function evalNotification(window) {
  const source = readStatic("static/notification.js").replace(/^export\s+/gm, "");
  return window.eval(`(() => {\n${source}\nreturn { showNotification };\n})()`);
}

test("toast pauses dismiss on hover, focus, and hidden tab, and stays mounted on innerHTML OOB swaps", () => {
  const dom = new JSDOM(
    '<!doctype html><html><body><div id="notification" class="notification" role="status" hidden></div></body></html>',
    { url: "https://janus.example/", runScripts: "outside-only" },
  );
  const { window } = dom;
  const scheduled = captureTimers(window);
  let hiddenTab = false;
  Object.defineProperty(window.document, "visibilityState", {
    configurable: true,
    get: () => (hiddenTab ? "hidden" : "visible"),
  });
  evalNotification(window);

  const notification = window.document.getElementById("notification");
  notification.innerHTML =
    '<span class="notification-content" data-dismiss-ms="8000"><button id="undo">Undo</button></span>';
  notification.dispatchEvent(new window.CustomEvent("htmx:oobAfterSwap", { bubbles: true }));
  assert.equal(notification.hidden, false);
  assert.equal(scheduled.at(-1).delay, 8000);

  notification.dispatchEvent(new window.Event("pointerenter"));
  assert.equal(scheduled.at(-1).cleared, true);
  notification.dispatchEvent(new window.Event("pointerleave"));
  assert.equal(scheduled.at(-1).cleared, false);

  notification.dispatchEvent(new window.Event("focusin"));
  assert.equal(scheduled.at(-1).cleared, true);
  notification.dispatchEvent(new window.Event("focusout"));
  assert.equal(scheduled.at(-1).cleared, false);

  hiddenTab = true;
  window.document.dispatchEvent(new window.Event("visibilitychange"));
  assert.equal(scheduled.at(-1).cleared, true);
  hiddenTab = false;
  window.document.dispatchEvent(new window.Event("visibilitychange"));
  assert.equal(scheduled.at(-1).cleared, false);

  scheduled.at(-1).callback();
  assert.equal(notification.hidden, true);
  dom.window.close();
});

test("watched progress bar previews optimistically and updates in place on OOB swap", () => {
  const dom = new JSDOM(
    `<!doctype html><html><body>
      <div id="watchlist-progress" data-watched="1" data-total="2">
        <div class="watchlist-progress-labels"><span class="watchlist-progress-count">1/2 Watched</span><span class="watchlist-progress-percent">50% Complete</span></div>
        <div class="progress-track" aria-valuenow="50"><div class="progress-fill" style="--progress: 0.50"></div></div>
      </div>
      <div class="timeline"><article data-item-id="9"><h3>Pilot</h3><button class="item-status" hx-vals='{"isWatched":true}'></button></article></div>
    </body></html>`,
    { url: "https://janus.example/watchlists/1", runScripts: "outside-only" },
  );
  const { window } = dom;
  window.eval(readStatic("static/watched.js"));
  const fill = window.document.querySelector(".progress-fill");
  const button = window.document.querySelector(".item-status");

  window.document.dispatchEvent(
    new window.CustomEvent("htmx:beforeRequest", { bubbles: true, detail: { elt: button } }),
  );
  assert.equal(fill.style.getPropertyValue("--progress"), "1.00");
  assert.equal(fill.classList.contains("complete"), true);
  assert.equal(
    window.document.querySelector(".progress-track").getAttribute("aria-valuenow"),
    "100",
  );

  window.document.dispatchEvent(
    new window.CustomEvent("htmx:afterRequest", {
      bubbles: true,
      detail: { elt: button, successful: false },
    }),
  );
  assert.equal(fill.style.getPropertyValue("--progress"), "0.50");
  assert.equal(fill.classList.contains("complete"), false);
  assert.equal(
    window.document.querySelector(".progress-track").getAttribute("aria-valuenow"),
    "50",
  );

  window.document.querySelector("article").classList.remove("is-watched");
  window.document.dispatchEvent(
    new window.CustomEvent("htmx:beforeRequest", { bubbles: true, detail: { elt: button } }),
  );
  assert.equal(fill.style.getPropertyValue("--progress"), "1.00");
  assert.equal(fill.classList.contains("complete"), true);

  const incoming = window.document.createElement("div");
  incoming.innerHTML = `<div id="watchlist-progress" data-watched="2" data-total="2">
    <div class="watchlist-progress-labels"><span>2/2 Watched</span><span>100% Complete</span></div>
    <div class="progress-track" aria-valuenow="100"><div class="progress-fill complete" style="--progress: 1.00"></div></div>
  </div>`;
  const oob = new window.CustomEvent("htmx:oobBeforeSwap", {
    bubbles: true,
    cancelable: true,
    detail: { target: window.document.getElementById("watchlist-progress"), fragment: incoming },
  });
  window.document.dispatchEvent(oob);
  assert.equal(oob.defaultPrevented, true);
  assert.equal(window.document.querySelector(".progress-fill"), fill);
  assert.match(window.document.getElementById("watchlist-progress").textContent, /2\/2 Watched/);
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
