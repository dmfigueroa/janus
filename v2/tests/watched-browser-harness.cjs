const http = require("node:http");
const path = require("node:path");
const { launchPinnedBrowser } = require("../../tools/playwright-browser.cjs");
const { page } = require("./watched-browser-page.cjs");

const root = path.resolve(__dirname, "..");
const pageUrl = "/watchlists/41?unwatched=false";

async function openPage(respond, html = page(false)) {
  const requests = [];
  const releases = [];
  const server = http.createServer((request, response) => {
    let body = "";
    request.on("data", (chunk) => {
      body += chunk;
    });
    request.on("end", async () => {
      if (!request.headers["hx-request"]) {
        response.writeHead(200, { "content-type": "text/html" });
        response.end(html);
        return;
      }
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
  const browserName = process.env.PLAYWRIGHT_BROWSERS?.split(",")[0]?.trim() || "chromium";
  const browser = await launchPinnedBrowser(browserName);
  const browserPage = await browser.newPage();
  await browserPage.goto(`http://127.0.0.1:${server.address().port}${pageUrl}`);
  await browserPage.addScriptTag({ path: path.join(root, "static/vendor/htmx.min.js") });
  await browserPage.addScriptTag({ path: path.join(root, "static/watched.js") });
  return {
    page: browserPage,
    requests,
    releases,
    close: async () => {
      await browserPage.close();
      await browser.close();
      await new Promise((resolve) => server.close(resolve));
    },
  };
}

function click(page, selector) {
  return page.evaluate((selector) => {
    document
      .querySelector(selector)
      .dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));
  }, selector);
}

function pressed(page) {
  return page.evaluate(
    () => document.querySelector(".item-status")?.getAttribute("aria-pressed") ?? "",
  );
}

function progressText(page) {
  return page.evaluate(() => document.getElementById("watchlist-progress")?.textContent ?? "");
}

function attribute(page, selector, name) {
  return page.evaluate(
    ([selector, name]) => document.querySelector(selector)?.getAttribute(name) ?? null,
    [selector, name],
  );
}

function hasClass(page, selector, name) {
  return page.evaluate(
    ([selector, name]) => document.querySelector(selector)?.classList.contains(name) ?? false,
    [selector, name],
  );
}

function isHidden(page, selector) {
  return page.evaluate((selector) => document.querySelector(selector)?.hidden ?? false, selector);
}

async function waitFor(predicate, message = "condition") {
  const deadline = Date.now() + 5000;
  while (Date.now() < deadline) {
    if (await predicate()) return;
    await new Promise((resolve) => setTimeout(resolve, 25));
  }
  throw new Error(`timed out waiting for ${message}`);
}

module.exports = {
  attribute,
  click,
  hasClass,
  isHidden,
  openPage,
  pageUrl,
  pressed,
  progressText,
  waitFor,
};
