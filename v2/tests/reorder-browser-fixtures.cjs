const { JSDOM } = require("jsdom");
const fs = require("node:fs");
const path = require("node:path");
const { evalStaticModule, patchCssEscape } = require("./jsdom-polyfills.cjs");
const root = path.resolve(__dirname, "..");

function installReorderModules(window) {
  patchCssEscape(window);
  const groups = fs
    .readFileSync(path.join(root, "static/watchlist-reorder-groups.js"), "utf8")
    .replaceAll(/^export /gm, "");
  const reorder = fs
    .readFileSync(path.join(root, "static/watchlist-reorder.js"), "utf8")
    .replace(/^import[\s\S]*?;\n/m, "");
  window.eval(`${groups}\n${reorder}`);
}

function timeline(itemIds) {
  const rows = itemIds
    .map(
      (id) =>
        `<article data-item-id="${id}"><button class="reorder-handle">Move ${id}</button></article>`,
    )
    .join("");
  return `<watchlist-reorder class="timeline" hx-post="/reorder?query=first" hx-trigger="reorder" hx-target="this" hx-select=".timeline > *" hx-swap="innerHTML">${rows}</watchlist-reorder>`;
}

function page(itemIds) {
  return `<span id="reorder-recovery" hidden hx-get="" hx-trigger="reconcile" hx-target=".timeline" hx-select=".timeline > *" hx-swap="innerHTML"></span><form><input id="query" value="first" /></form>${timeline(itemIds).replace("</watchlist-reorder>", '<p id="reorder-status" role="status"></p></watchlist-reorder>')}`;
}

function setScrollPosition(window, scrollY) {
  if (!scrollY) return;
  Object.defineProperty(window, "scrollY", { value: scrollY, configurable: true });
}

function stubClientRects(window) {
  window.HTMLElement.prototype.getClientRects = () => [1];
}

function openReorderPage(markup, respond, { scrollY = 0 } = {}) {
  const dom = new JSDOM(markup, {
    url: "https://janus.example/v2/watchlists/41?query=first",
    runScripts: "outside-only",
  });
  const { window } = dom;
  const scrolled = [];
  window.scrollTo = ({ top }) => scrolled.push(top);
  setScrollPosition(window, scrollY);
  stubClientRects(window);
  window.eval(fs.readFileSync(path.join(root, "static/vendor/Sortable.min.js"), "utf8"));
  const calls = [];
  function requestOptions(event) {
    if (event.type === "reorder")
      return { method: "POST", body: event.target.getAttribute("hx-vals") };
  }
  async function respondToTrigger(event) {
    const source = event.target;
    const options = requestOptions(event);
    const detail = { path: source.getAttribute("hx-post") || window.location.href };
    source.dispatchEvent(new window.CustomEvent("htmx:configRequest", { detail, bubbles: true }));
    calls.push({ url: detail.path, options });
    const response = await respond(detail.path, options);
    if (response.ok) {
      const result = new window.DOMParser().parseFromString(await response.text(), "text/html");
      const timeline = window.document.querySelector(".timeline");
      if (timeline) {
        timeline.dispatchEvent(
          new window.CustomEvent("htmx:beforeSwap", {
            detail: { target: timeline, requestConfig: { elt: source } },
            bubbles: true,
            cancelable: true,
          }),
        );
        timeline.replaceChildren(...result.querySelector(".timeline").childNodes);
        timeline.dispatchEvent(
          new window.CustomEvent("htmx:afterSwap", {
            detail: { target: timeline, requestConfig: { elt: source } },
            bubbles: true,
          }),
        );
      }
    }
    source.dispatchEvent(
      new window.CustomEvent("htmx:afterRequest", {
        detail: { successful: response.ok },
        bubbles: true,
      }),
    );
  }
  window.document.addEventListener("reorder", respondToTrigger);
  window.document.addEventListener("reconcile", respondToTrigger);
  evalStaticModule(window, "app.js");
  installReorderModules(window);
  return { dom, window, calls, scrolled };
}

function whenStatus(window, pattern) {
  const timelineElement = window.document.querySelector(".timeline");
  const matches = () =>
    pattern.test(window.document.getElementById("reorder-status")?.textContent ?? "");
  return new Promise((resolve) => {
    const observer = new window.MutationObserver(() => {
      if (!matches()) return;
      observer.disconnect();
      resolve();
    });
    observer.observe(timelineElement, { childList: true, characterData: true, subtree: true });
    if (matches()) {
      observer.disconnect();
      resolve();
    }
  });
}

function whenReorderSettled(window, statusText) {
  const timelineElement = window.document.querySelector(".timeline");
  const ready = () => {
    const status = window.document.getElementById("reorder-status");
    return status?.textContent === statusText && !timelineElement.hasAttribute("aria-busy");
  };
  return new Promise((resolve) => {
    const observer = new window.MutationObserver(() => {
      if (!ready()) return;
      observer.disconnect();
      resolve();
    });
    observer.observe(timelineElement, {
      attributes: true,
      attributeFilter: ["aria-busy"],
      childList: true,
      characterData: true,
      subtree: true,
    });
    if (ready()) {
      observer.disconnect();
      resolve();
    }
  });
}

module.exports = {
  installReorderModules,
  openReorderPage,
  page,
  stubClientRects,
  timeline,
  whenReorderSettled,
  whenStatus,
};
