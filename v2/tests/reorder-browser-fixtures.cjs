const fs = require("node:fs");
const path = require("node:path");
const { openPage } = require("./playwright-session.cjs");

const root = path.resolve(__dirname, "..");
const readStatic = (name) => fs.readFileSync(path.join(root, "static", name), "utf8");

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

async function installReorderModules(page) {
  const groups = readStatic("watchlist-reorder-groups.js").replace(/^export /m, "");
  const reorder = readStatic("watchlist-reorder.js").replace(/^import .*;\n/, "");
  await page.evaluate(`(() => { ${groups}\n${reorder} })()`);
}

async function openReorderPage(markup, responses = {}, { scrollY = 0 } = {}) {
  const session = await openPage({
    markup,
    urlPath: "/watchlists/41?query=first",
    respond: async (_request, response) => {
      response.writeHead(204);
      response.end();
    },
  });
  const { page } = session;
  await page.addScriptTag({ path: path.join(root, "static/vendor/Sortable.min.js") });
  await page.addScriptTag({ path: path.join(root, "static/app.js") });
  await installReorderModules(page);
  await page.evaluate(
    ({ responses, scrollY }) => {
      window.__calls = [];
      window.__scrolled = [];
      if (scrollY) {
        Object.defineProperty(window, "scrollY", { value: scrollY, configurable: true });
      }
      window.scrollTo = ({ top }) => window.__scrolled.push(top);
      const respondToTrigger = async (event) => {
        const source = event.target;
        const trigger = event.type;
        const options =
          trigger === "reorder"
            ? { method: "POST", body: source.getAttribute("hx-vals") }
            : undefined;
        const detail = { path: source.getAttribute("hx-post") || window.location.href };
        source.dispatchEvent(new CustomEvent("htmx:configRequest", { detail, bubbles: true }));
        window.__calls.push({ url: detail.path, options });
        await Promise.resolve();
        const response = responses[trigger] ?? { ok: false };
        if (response.ok) {
          const result = new DOMParser().parseFromString(response.text, "text/html");
          const timelineElement = document.querySelector(".timeline");
          timelineElement.dispatchEvent(
            new CustomEvent("htmx:beforeSwap", {
              detail: { target: timelineElement, requestConfig: { elt: source } },
              bubbles: true,
              cancelable: true,
            }),
          );
          timelineElement.replaceChildren(...result.querySelector(".timeline").childNodes);
          timelineElement.dispatchEvent(
            new CustomEvent("htmx:afterSwap", {
              detail: { target: timelineElement, requestConfig: { elt: source } },
              bubbles: true,
            }),
          );
        }
        source.dispatchEvent(
          new CustomEvent("htmx:afterRequest", {
            detail: { successful: response.ok },
            bubbles: true,
          }),
        );
      };
      document.addEventListener("reorder", respondToTrigger);
      document.addEventListener("reconcile", respondToTrigger);
    },
    { responses, scrollY },
  );
  return session;
}

module.exports = { openReorderPage, page, timeline };
