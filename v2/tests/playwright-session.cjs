const fs = require("node:fs");
const http = require("node:http");
const path = require("node:path");
const { launchPinnedBrowser } = require("../../tools/playwright-browser.cjs");

const root = path.resolve(__dirname, "..");
const imports = {
  "@janus/item-edit-fields": "/static/item-edit-fields.js",
  "@janus/lazy-dialog": "/static/lazy-dialog.js",
  "@janus/notification": "/static/notification.js",
  "@janus/request-element": "/static/request-element.js",
  "@janus/watchlist-focus-morph": "/static/watchlist-focus-morph.js",
  "@janus/watchlist-reorder-groups": "/static/watchlist-reorder-groups.js",
};

function importMapTag() {
  return `<script type="importmap">${JSON.stringify({ imports })}</script>`;
}

function withImportMap(markup) {
  if (markup.includes("<head>")) return markup.replace("<head>", `<head>${importMapTag()}`);
  return `<!doctype html><html><head>${importMapTag()}</head><body>${markup}</body></html>`;
}

function contentType(file) {
  if (file.endsWith(".css")) return "text/css";
  if (file.endsWith(".html")) return "text/html";
  return "text/javascript";
}

function serveStatic(request, response) {
  if (!request.url.startsWith("/static/")) return false;
  const file = path.join(root, request.url);
  if (!file.startsWith(root) || !fs.existsSync(file)) return false;
  response.writeHead(200, { "content-type": contentType(file) });
  response.end(fs.readFileSync(file));
  return true;
}

async function startServer(respond) {
  const server = http.createServer((request, response) => {
    let body = "";
    request.on("data", (chunk) => {
      body += chunk;
    });
    request.on("end", async () => {
      if (serveStatic(request, response)) return;
      await respond(request, response, body);
    });
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  return { server, origin: `http://127.0.0.1:${server.address().port}` };
}

function browserName() {
  return process.env.PLAYWRIGHT_BROWSERS?.split(",")[0]?.trim() || "chromium";
}

async function openPage({ markup, respond, browser, urlPath = "/" }) {
  const { server, origin } = await startServer(async (request, response, body) => {
    if (!request.headers["hx-request"]) {
      response.writeHead(200, { "content-type": "text/html" });
      response.end(withImportMap(markup));
      return;
    }
    await respond(request, response, body);
  });
  const launched = browser ?? (await launchPinnedBrowser(browserName()));
  const page = await launched.newPage();
  await page.goto(`${origin}${urlPath}`);
  return {
    page,
    origin,
    close: async () => {
      await page.close();
      if (!browser) await launched.close();
      await new Promise((resolve) => server.close(resolve));
    },
  };
}

async function loadModule(page, url) {
  await page.addScriptTag({ type: "module", url });
}

module.exports = { loadModule, openPage, startServer, withImportMap };
