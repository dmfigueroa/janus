const { JSDOM } = require("jsdom");
const fs = require("node:fs");
const http = require("node:http");
const path = require("node:path");
const { patchCssEscape, patchXPathEvaluate } = require("./jsdom-polyfills.cjs");
const { page } = require("./watched-browser-page.cjs");

const { pageEvents, source } = require("./dialog-browser-modules.cjs");

const root = path.resolve(__dirname, "..");
const pageUrl = "/watchlists/41?unwatched=false";

function whenHtmxLoaded(window) {
  return new Promise((resolve) => {
    window.document.addEventListener("htmx:load", () => resolve(), { once: true });
  });
}

function waitFor(predicate) {
  const deadline = Date.now() + 2000;
  return new Promise((resolve, reject) => {
    const timer = setInterval(() => {
      if (predicate()) {
        clearInterval(timer);
        resolve();
      } else if (Date.now() > deadline) {
        clearInterval(timer);
        reject(new Error("timed out waiting for the watched request to settle"));
      }
    }, 10);
  });
}

async function openPage(respond, html = page(false)) {
  const requests = [];
  const releases = [];
  const server = http.createServer((request, response) => {
    let body = "";
    request.on("data", (chunk) => {
      body += chunk;
    });
    request.on("end", async () => {
      let release = () => {};
      const held = new Promise((resolve) => {
        release = resolve;
      });
      releases.push(release);
      requests.push({ method: request.method, url: request.url, body, headers: request.headers });
      await held;
      respond(request, response, body);
    });
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const dom = new JSDOM(html, {
    url: `http://127.0.0.1:${server.address().port}${pageUrl}`,
    runScripts: "outside-only",
  });
  const { window } = dom;
  patchCssEscape(window);
  patchXPathEvaluate(window);
  const ready = whenHtmxLoaded(window);
  window.eval(fs.readFileSync(path.join(root, "static/vendor/htmx.min.js"), "utf8"));
  window.eval(`${pageEvents()}\n${source("static/app.js")}`);
  await ready;
  return {
    window,
    requests,
    releases,
    close: async () => {
      dom.window.close();
      await new Promise((resolve) => server.close(resolve));
    },
  };
}

function click(window, selector) {
  window.document
    .querySelector(selector)
    .dispatchEvent(new window.MouseEvent("click", { bubbles: true, cancelable: true }));
}

function pressed(window) {
  return window.document.querySelector(".item-status").getAttribute("aria-pressed");
}

function progressText(window) {
  return window.document.getElementById("watchlist-progress").textContent;
}

function afterSettle(window) {
  return new Promise((resolve) => {
    window.document.addEventListener("htmx:afterSettle", resolve, { once: true });
  });
}

module.exports = { afterSettle, click, openPage, pageUrl, pressed, progressText, waitFor };
