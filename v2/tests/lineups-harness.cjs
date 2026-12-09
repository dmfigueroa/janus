const fs = require("node:fs");
const path = require("node:path");
const { dialogModules } = require("./dialog-browser-modules.cjs");
const { openPage } = require("./playwright-session.cjs");

const root = path.resolve(__dirname, "..");

function rowHtml(key, ref, name, canUp, canDown, isCustom) {
  const customButtons = isCustom
    ? `<button type="button" data-lineup-editor-open="edit-6">Edit</button><button type="button" data-lineup-delete-open="delete-6">Delete</button>`
    : "";
  return `<li data-lineup-key="${key}" data-lineup-ref="${ref}" data-lineup-name="${name}"><div class="lineup-manage-row"><button type="button" class="lineup-drag-handle" aria-label="Drag ${name}" data-lineup-drag-handle></button><div><p>${name}</p></div><form data-lineup-enable-form><input type="hidden" name="reference" value="${ref}" /><input type="hidden" name="enabled" value="false" /><label><input type="checkbox" name="enabled" value="true" checked data-lineup-enable />Show</label></form><div><button type="button" aria-label="Move ${name} up" data-lineup-move="-1" ${canUp ? "" : "disabled"}></button><button type="button" aria-label="Move ${name} down" data-lineup-move="1" ${canDown ? "" : "disabled"}></button>${customButtons}</div><p data-lineup-row-error role="alert" hidden></p></div></li>`;
}

function listHtml(order) {
  return `<ul id="lineups-list">${order
    .map((entry, idx) =>
      rowHtml(entry.key, entry.ref, entry.name, idx > 0, idx + 1 < order.length, entry.custom),
    )
    .join("")}</ul>`;
}

function manageMarkup(order) {
  return `<main><button type="button" data-lineup-editor-open="create">Create lineup</button><p id="lineup-reorder-status" role="status" aria-live="polite"></p><p id="lineup-reorder-error" role="alert" hidden></p><lineup-reorder id="lineup-reorder">${listHtml(order)}</lineup-reorder><div id="lineups-recovery" hidden></div><p id="request-error" role="alert" hidden></p><dialog id="lineup-editor-dialog" closedby="any"><form id="lineup-editor-form"></form></dialog><dialog id="lineup-delete-dialog" closedby="any"><form id="lineup-delete-form"></form></dialog></main>`;
}

function editorFormHtml() {
  return `<form id="lineup-editor-form" novalidate data-lineup-editor-form><h2 id="lineup-editor-title">Create lineup</h2><input id="lineup-name" name="name" type="text" value="" autofocus /><p id="lineup-name-error" role="alert"></p><lineup-watchlist-filter><p data-lineup-selected-count aria-live="polite">0 selected</p><input id="lineup-watchlist-search" type="text" data-lineup-search /><input id="lineup-selected-only" type="checkbox" data-lineup-selected-only /><div data-lineup-choices><label data-lineup-choice data-choice-name="Star Wars"><input type="checkbox" name="watchlistIds" value="2" data-lineup-choice-input />Star Wars</label><label data-lineup-choice data-choice-name="Paused Books"><input type="checkbox" name="watchlistIds" value="4" data-lineup-choice-input />Paused Books</label></div><div data-lineup-no-matches hidden><p>No watchlists match your filters.</p><button type="button" data-lineup-clear-filters>Clear filters</button></div><p data-lineup-add-later>You can add watchlists later.</p></lineup-watchlist-filter><p id="lineup-editor-error" role="alert" data-lineup-general-error hidden></p><button type="button" commandfor="lineup-editor-dialog" command="request-close">Cancel</button><button type="submit" data-lineup-editor-submit><span class="submit-label-idle">Create lineup</span><span class="submit-label-busy">Saving…</span></button></form>`;
}

function deleteFormHtml() {
  return `<form id="lineup-delete-form" data-lineup-delete-form><h2 id="lineup-delete-title">Delete Friends?</h2><p>Watchlists will not be deleted.</p><p data-lineup-delete-error role="alert" hidden></p><footer data-lineup-delete-footer><button type="button" commandfor="lineup-delete-dialog" command="request-close" autofocus>Cancel</button><button type="submit" data-lineup-delete-submit><span class="submit-label-idle">Delete lineup</span><span class="submit-label-busy">Deleting…</span></button></footer></form>`;
}

async function boot(order) {
  const session = await openPage({
    markup: manageMarkup(order),
    respond: async (_request, response) => {
      response.writeHead(204);
      response.end();
    },
  });
  const manage = fs.readFileSync(path.join(root, "static/lineups-manage.js"), "utf8");
  const enable = fs.readFileSync(path.join(root, "static/lineup-enable.js"), "utf8");
  const editor = dialogModules("static/lineup-editor.js");
  const filter = fs.readFileSync(path.join(root, "static/lineup-watchlist-filter.js"), "utf8");
  await session.page.evaluate(
    `(() => { ${manage} })();\n(() => { ${enable} })();\n(() => { ${editor} })();\n(() => { ${filter} })();`,
  );
  return session;
}

module.exports = { boot, deleteFormHtml, editorFormHtml, listHtml, manageMarkup, rowHtml };
