const { test } = require("node:test");
const assert = require("node:assert/strict");
const { JSDOM } = require("jsdom");
const { pageEvents } = require("./dialog-browser-modules.cjs");

function pageHideEvent(window, persisted) {
  const event = new window.Event("pagehide");
  Object.defineProperty(event, "persisted", { value: persisted });
  return event;
}

test("createPageController keeps listeners alive across bfcache pagehide and aborts on real unload", () => {
  const dom = new JSDOM("<!doctype html><html><body><button id='tap'>Tap</button></body></html>", {
    url: "https://janus.example/",
    runScripts: "outside-only",
  });
  const { window } = dom;
  const controller = window.eval(`(() => {\n${pageEvents()}\nreturn createPageController();\n})()`);
  let clicks = 0;
  window.document.getElementById("tap").addEventListener(
    "click",
    () => {
      clicks += 1;
    },
    { signal: controller.signal },
  );

  window.dispatchEvent(pageHideEvent(window, true));
  assert.equal(controller.signal.aborted, false);
  window.document.getElementById("tap").click();
  assert.equal(clicks, 1);

  window.dispatchEvent(pageHideEvent(window, false));
  assert.equal(controller.signal.aborted, true);
  window.document.getElementById("tap").click();
  assert.equal(clicks, 1);

  window.close();
});
