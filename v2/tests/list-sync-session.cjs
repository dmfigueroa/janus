const http = require("node:http");
const path = require("node:path");
const { launchPinnedBrowser } = require("../../tools/playwright-browser.cjs");

const root = path.resolve(__dirname, "..");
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
  const deadline = Date.now() + 2000;
  while (!(await predicate())) {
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
  const server = http.createServer(async (request, response) => {
    if (!request.headers["hx-request"]) {
      response.writeHead(200, { "content-type": "text/html" });
      response.end(markup);
      return;
    }
    seen.push(request.url);
    const gate = gates.get(request.url);
    if (gate) await gate;
    respond(request, response);
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  const browserName = process.env.PLAYWRIGHT_BROWSERS?.split(",")[0]?.trim() || "chromium";
  const browser = await launchPinnedBrowser(browserName);
  const browserPage = await browser.newPage();
  await browserPage.goto(`http://127.0.0.1:${port}/`);
  await browserPage.evaluate(() => {
    window.connectedSwaps = [];
    document.addEventListener("htmx:beforeSwap", (event) => {
      window.connectedSwaps.push(event.detail.target?.isConnected === true);
    });
  });
  await browserPage.addScriptTag({ path: path.join(root, "static/vendor/htmx.min.js") });
  await browserPage.addScriptTag({ path: path.join(root, "static/app.js") });
  return {
    page: browserPage,
    seen,
    gates,
    close: async () => {
      await browserPage.close();
      await browser.close();
      await new Promise((resolve) => server.close(resolve));
    },
  };
}

function liveGen(page) {
  return page.evaluate(() => document.getElementById("list")?.dataset.gen ?? "");
}

function connectedSwaps(page) {
  return page.evaluate(() => window.connectedSwaps.every(Boolean));
}

async function click(page, id) {
  await page.evaluate((id) => document.getElementById(id).click(), id);
  await new Promise((resolve) => setTimeout(resolve, 20));
}

module.exports = {
  click,
  connectedSwaps,
  hold,
  liveGen,
  mixedPage,
  open,
  page,
  root,
  waitFor,
};
