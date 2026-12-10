const fs = require("node:fs");
const http = require("node:http");
const path = require("node:path");
const { JSDOM } = require("jsdom");
const { pageEvents, source } = require("./dialog-browser-modules.cjs");
const { patchXPathEvaluate } = require("./jsdom-polyfills.cjs");

const root = path.resolve(__dirname, "..");
const htmxSource = fs.readFileSync(path.join(root, "static/vendor/htmx.min.js"), "utf8");
const appSource = `${pageEvents()}\n${source("static/app.js")}`;
const documentStart =
  '<!doctype html><html><head><meta name="htmx-config" content=\'{"disableInheritance":true}\' /></head><body>';
const syncAttribute = 'hx-sync="#list-requests:queue all"';

function button(id, url, synced) {
  const sync = synced ? ` ${syncAttribute}` : "";
  return `<button id="${id}" hx-post="${url}" hx-target="#list" hx-swap="outerHTML"${sync}>${id}</button>`;
}

function page({ synced, outside = false }) {
  const trailing = outside ? button("outside", "/outside", synced) : "";
  const list = `${button("first", "/first", synced)}${button("second", "/second", synced)}`;
  return `${documentStart}<div id="list-requests"><div id="list">${list}</div>${trailing}</div></body></html>`;
}

function mixedPage(firstUrl) {
  const controls = `${button("search-a", firstUrl, true)}${button("search-b", "/search-b", true)}`;
  const list = `<div id="list">${button("card", "/card", true)}</div>`;
  return `${documentStart}<div id="list-requests">${controls}${list}</div></body></html>`;
}

function hold(gates, url) {
  let release = () => {};
  const gate = new Promise((resolve) => {
    release = resolve;
  });
  gates.set(url, gate);
  return release;
}

async function waitFor(predicate) {
  const deadline = Date.now() + 1000;
  while (!predicate()) {
    if (Date.now() > deadline) return false;
    await new Promise((resolve) => setTimeout(resolve, 10));
  }
  return true;
}

function respond(request, response) {
  if (request.url === "/noop") {
    response.writeHead(204);
    response.end();
    return;
  }
  response.writeHead(200, { "content-type": "text/html" });
  response.end(`<div id="list" data-gen="${request.url}">${request.url}</div>`);
}

async function open(markup) {
  const gates = new Map();
  const seen = [];
  const connectedSwaps = [];
  const server = http.createServer(async (request, response) => {
    seen.push(request.url);
    const gate = gates.get(request.url);
    if (gate) await gate;
    respond(request, response);
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  const dom = new JSDOM(markup, {
    url: `http://127.0.0.1:${port}/`,
    runScripts: "outside-only",
  });
  patchXPathEvaluate(dom.window);
  dom.window.document.addEventListener("htmx:beforeSwap", (event) => {
    connectedSwaps.push(event.detail.target?.isConnected === true);
  });
  dom.window.eval(htmxSource);
  dom.window.eval(appSource);
  return {
    dom,
    seen,
    gates,
    connectedSwaps,
    close: async () => {
      dom.window.close();
      await new Promise((resolve) => server.close(resolve));
    },
  };
}

function liveGen(window) {
  return window.document.getElementById("list")?.dataset.gen ?? "";
}

async function click(window, id) {
  window.document.getElementById(id).click();
  await new Promise((resolve) => window.setTimeout(resolve, 20));
}

module.exports = { click, hold, liveGen, mixedPage, open, page, root, waitFor };
