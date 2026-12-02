const { test } = require("node:test");
const assert = require("node:assert/strict");
const { JSDOM } = require("jsdom");
const fs = require("node:fs");
const path = require("node:path");
const { patchHtmlDialogElement, patchXPathEvaluate } = require("./jsdom-polyfills.cjs");

const root = path.resolve(__dirname, "..");

function rowHtml(key, ref, name, canUp, canDown, isCustom) {
  const customButtons = isCustom
    ? `<button type="button" data-lineup-editor-open="edit-6">Edit</button><button type="button" data-lineup-delete-open="delete-6">Delete</button>`
    : "";
  return `<li data-lineup-key="${key}" data-lineup-ref="${ref}" data-lineup-name="${name}"><div class="lineup-manage-row"><button type="button" class="lineup-drag-handle" aria-label="Drag ${name}" data-lineup-drag-handle></button><div><p>${name}</p></div><label><input type="checkbox" checked data-lineup-enable data-lineup-ref="${ref}" />Show</label><div><button type="button" aria-label="Move ${name} up" data-lineup-move="-1" ${canUp ? "" : "disabled"}></button><button type="button" aria-label="Move ${name} down" data-lineup-move="1" ${canDown ? "" : "disabled"}></button>${customButtons}</div><p data-lineup-row-error role="alert" hidden></p></div></li>`;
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
  return `<form id="lineup-editor-form" novalidate data-lineup-editor-form><h2 id="lineup-editor-title">Create lineup</h2><input id="lineup-name" name="name" type="text" value="" autofocus /><p id="lineup-name-error" role="alert"></p><p data-lineup-selected-count aria-live="polite">0 selected</p><input id="lineup-watchlist-search" type="text" data-lineup-search /><input id="lineup-selected-only" type="checkbox" data-lineup-selected-only /><div data-lineup-choices><label data-lineup-choice data-choice-name="Star Wars"><input type="checkbox" name="watchlistIds" value="2" data-lineup-choice-input />Star Wars</label><label data-lineup-choice data-choice-name="Paused Books"><input type="checkbox" name="watchlistIds" value="4" data-lineup-choice-input />Paused Books</label></div><div data-lineup-no-matches hidden><p>No watchlists match your filters.</p><button type="button" data-lineup-clear-filters>Clear filters</button></div><p data-lineup-add-later>You can add watchlists later.</p><p id="lineup-editor-error" role="alert" data-lineup-general-error hidden></p><span data-lineup-saving-status role="status" aria-live="polite"></span><button type="button" commandfor="lineup-editor-dialog" command="request-close">Cancel</button><button type="submit" data-lineup-editor-submit data-idle-label="Create lineup" data-busy-label="Saving…">Create lineup</button></form>`;
}

function deleteFormHtml() {
  return `<form id="lineup-delete-form" data-lineup-delete-form><h2 id="lineup-delete-title">Delete Friends?</h2><p>Watchlists will not be deleted.</p><p data-lineup-delete-error role="alert" hidden></p><footer data-lineup-delete-footer><button type="button" commandfor="lineup-delete-dialog" command="request-close" autofocus>Cancel</button><button type="submit" data-lineup-delete-submit data-idle-label="Delete lineup" data-busy-label="Deleting…">Delete lineup</button></footer></form>`;
}

function boot(order) {
  const dom = new JSDOM(manageMarkup(order), {
    url: "https://janus.example/v2/rotations",
    runScripts: "outside-only",
  });
  patchXPathEvaluate(dom.window);
  patchHtmlDialogElement(dom.window);
  const helpers = fs
    .readFileSync(path.join(root, "static/lineups-helpers.js"), "utf8")
    .replaceAll(/^export /gm, "");
  const manage = fs
    .readFileSync(path.join(root, "static/lineups-manage.js"), "utf8")
    .replace(/^import [\s\S]*?;\n/m, "");
  const editor = fs
    .readFileSync(path.join(root, "static/lineup-editor.js"), "utf8")
    .replace(/^import [\s\S]*?;\n/m, "");
  dom.window.eval(`${helpers}\n${manage}\n${editor}`);
  return { dom, window: dom.window, document: dom.window.document };
}

test("arrow reorder announces moved position, reconciles on failure, and enable rollback shows row error", async () => {
  const initial = [
    { key: "system-movie", ref: "system:movie", name: "Movies", custom: false },
    { key: "custom-6", ref: "custom:6", name: "Friends", custom: true },
  ];
  const { dom, window, document } = boot(initial);
  const reorder = document.getElementById("lineup-reorder");
  const recovery = document.getElementById("lineups-recovery");
  const requests = [];

  reorder.addEventListener("reorder", () => {
    const vals = JSON.parse(reorder.getAttribute("hx-vals"));
    requests.push(vals.references);
    const succeed = requests.length === 1;
    if (succeed) {
      document.getElementById("lineups-list").outerHTML = listHtml([initial[1], initial[0]]);
      document.dispatchEvent(
        new window.CustomEvent("htmx:afterSwap", {
          bubbles: true,
          detail: { target: document.getElementById("lineups-list") },
        }),
      );
    }
    reorder.dispatchEvent(
      new window.CustomEvent("htmx:afterRequest", {
        bubbles: true,
        detail: {
          elt: reorder,
          successful: succeed,
          xhr: { getResponseHeader: () => (succeed ? null : "Reorder failed.") },
        },
      }),
    );
  });
  recovery.addEventListener("reconcile", () => {
    document.getElementById("lineups-list").outerHTML = listHtml([initial[1], initial[0]]);
    recovery.dispatchEvent(
      new window.CustomEvent("htmx:afterRequest", {
        bubbles: true,
        detail: { elt: recovery, successful: true },
      }),
    );
  });

  document.querySelector('[aria-label="Move Friends up"]').click();
  await new Promise((resolve) => setTimeout(resolve, 10));
  assert.deepEqual(requests, ["custom:6,system:movie"]);
  assert.equal(
    document.getElementById("lineup-reorder-status").textContent,
    "Friends moved to position 1 of 2.",
  );

  // Second reorder fails -> shows alert and restores authoritative order without fake announcement.
  document.querySelector('[aria-label="Move Friends down"]').click();
  await new Promise((resolve) => setTimeout(resolve, 10));
  assert.equal(document.getElementById("lineup-reorder-error").textContent, "Reorder failed.");
  assert.equal(document.getElementById("lineup-reorder-error").hidden, false);
  assert.equal(document.querySelector("li[data-lineup-key]").dataset.lineupKey, "custom-6");

  // Failed enable toggle reverts checkbox and renders row-level alert.
  const toggle = document.querySelector("[data-lineup-enable]");
  toggle.addEventListener("enable-change", () => {
    document.dispatchEvent(
      new window.CustomEvent("htmx:afterRequest", {
        bubbles: true,
        detail: {
          elt: toggle,
          successful: false,
          xhr: { getResponseHeader: () => "Toggle failed." },
        },
      }),
    );
  });
  toggle.checked = false;
  toggle.dispatchEvent(new window.Event("change", { bubbles: true }));
  assert.equal(toggle.checked, true);
  assert.equal(
    toggle.closest(".lineup-manage-row").querySelector("[data-lineup-row-error]").textContent,
    "Toggle failed.",
  );
  dom.window.close();
});

test("editor validates empty name, filters watchlists, blocks Enter in search, and delete dialog autofocuses Cancel", () => {
  const initial = [{ key: "custom-6", ref: "custom:6", name: "Friends", custom: true }];
  const { dom, window, document } = boot(initial);
  const createButton = document.querySelector('[data-lineup-editor-open="create"]');
  createButton.click();
  document.getElementById("lineup-editor-form").outerHTML = editorFormHtml();
  document.dispatchEvent(
    new window.CustomEvent("htmx:afterSwap", {
      bubbles: true,
      detail: { target: document.getElementById("lineup-editor-form") },
    }),
  );

  const dialog = document.getElementById("lineup-editor-dialog");
  const form = document.getElementById("lineup-editor-form");
  const nameInput = document.getElementById("lineup-name");
  assert.equal(dialog.open, true);
  assert.equal(document.activeElement, nameInput);

  // Empty submit shows inline validation error and focuses Name.
  const submitEvent = new window.Event("submit", { bubbles: true, cancelable: true });
  form.dispatchEvent(submitEvent);
  assert.equal(submitEvent.defaultPrevented, true);
  assert.equal(nameInput.getAttribute("aria-invalid"), "true");
  assert.equal(
    document.getElementById("lineup-name-error").textContent,
    "Enter a name for this lineup.",
  );

  // Search filtering, Enter prevention, Show selected only, and Clear filters.
  const search = document.getElementById("lineup-watchlist-search");
  const enter = new window.KeyboardEvent("keydown", {
    key: "Enter",
    bubbles: true,
    cancelable: true,
  });
  search.dispatchEvent(enter);
  assert.equal(enter.defaultPrevented, true);

  const pausedInput = document.querySelector('input[value="4"]');
  pausedInput.checked = true;
  pausedInput.dispatchEvent(new window.Event("change", { bubbles: true }));
  assert.equal(document.querySelector("[data-lineup-selected-count]").textContent, "1 selected");

  search.value = "nomatch";
  search.dispatchEvent(new window.Event("input", { bubbles: true }));
  assert.equal(document.querySelector("[data-lineup-no-matches]").hidden, false);
  document.querySelector("[data-lineup-clear-filters]").click();
  assert.equal(search.value, "");
  assert.equal(document.querySelector("[data-lineup-no-matches]").hidden, true);
  assert.equal(pausedInput.checked, true);

  // Cancel restores focus to Create lineup button.
  dialog.close();
  assert.equal(document.activeElement, createButton);

  // Delete confirmation dialog autofocuses Cancel.
  document.querySelector('[data-lineup-delete-open="delete-6"]').click();
  document.getElementById("lineup-delete-form").outerHTML = deleteFormHtml();
  document.dispatchEvent(
    new window.CustomEvent("htmx:afterSwap", {
      bubbles: true,
      detail: { target: document.getElementById("lineup-delete-form") },
    }),
  );
  const deleteDialog = document.getElementById("lineup-delete-dialog");
  assert.equal(deleteDialog.open, true);
  assert.equal(document.activeElement.textContent.trim(), "Cancel");
  dom.window.close();
});
