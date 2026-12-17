const { test } = require("node:test");
const assert = require("node:assert/strict");
const { JSDOM } = require("jsdom");
const fs = require("node:fs");
const path = require("node:path");
const { patchHtmlDialogElement } = require("./jsdom-polyfills.cjs");
const { dialogModules } = require("./dialog-browser-modules.cjs");
const root = path.resolve(__dirname, "..");

function searchPage() {
  return `
    <div id="search-screen">
      <section id="search-results">
        <button id="open-custom" type="button" commandfor="custom-item-dialog" command="show-modal" data-custom-item-open>Create Custom Item</button>
      </section>
      <dialog id="search-dialog" class="dialog" closedby="any" aria-labelledby="search-dialog-title">
        <h2 id="search-dialog-title" class="visually-hidden">Media details</h2>
      </dialog>
      <dialog id="custom-item-dialog" class="dialog" closedby="any" aria-labelledby="custom-item-dialog-title" data-custom-item-dialog data-reset-on-close>
        <h2 id="custom-item-dialog-title">Add custom item</h2>
        <form id="custom-item-form" method="post" action="/search/custom" hx-post="/search/custom" hx-target="#custom-item-form" hx-swap="outerHTML">
          <input id="custom-item-title" name="title" type="text" value="" required pattern=".*\\S.*" autofocus />
          <p id="custom-item-title-error" class="form-error" role="alert"></p>
          <select id="custom-item-type" name="mediaType">
            <option value="movie" selected>Movie</option>
            <option value="book">Book</option>
          </select>
          <input id="custom-item-year" name="year" type="text" value="" />
          <p id="custom-item-year-error" class="form-error" role="alert"></p>
          <textarea id="custom-item-overview" name="overview"></textarea>
          <div id="custom-watchlist-options" role="radiogroup">
            <label><input type="radio" name="watchlistId" value="42" data-order="release" data-anticipated required checked />Release Queue</label>
            <label><input type="radio" name="watchlistId" value="41" data-order="custom" required />Custom Queue</label>
          </div>
          <fieldset id="custom-item-insertion">
            <label><input type="radio" name="insertionPosition" value="beginning" /> Beginning</label>
            <label><input type="radio" name="insertionPosition" value="end" checked /> End</label>
          </fieldset>
          <p id="custom-item-form-error" class="form-error" role="alert"></p>
          <span id="custom-item-pending" class="htmx-indicator" role="status">Adding…</span>
          <button type="button" commandfor="custom-item-dialog" command="request-close">Cancel</button>
          <button type="submit">Add item</button>
        </form>
      </dialog>
    </div>
    <p id="notification" role="status" aria-live="polite" hidden></p>`;
}

function detailFragment() {
  return `
    <button type="button" class="dialog-close" commandfor="search-dialog" command="request-close" autofocus>Close</button>
    <div class="search-detail">
      <h2 id="search-dialog-title">Local Screening</h2>
      <form id="search-watchlist-filter" hidden hx-get="/search/watchlists"></form>
      <form id="search-add-form" class="search-add-form" hx-post="/search/add">
        <input id="search-watchlist-input" type="search" name="q" form="search-watchlist-filter" value="" />
        <div id="search-watchlist-options" role="radiogroup">
          <label><input type="radio" name="watchlistId" value="42" data-order="release" data-anticipated required checked />Release Queue</label>
          <label><input type="radio" name="watchlistId" value="41" data-order="custom" required />Custom Queue</label>
        </div>
        <fieldset id="search-insertion">
          <label><input type="radio" name="insertionPosition" value="beginning" /> Beginning</label>
          <label><input type="radio" name="insertionPosition" value="end" checked /> End</label>
        </fieldset>
        <button type="submit" class="search-add-submit">Add</button>
      </form>
    </div>`;
}

function openPage() {
  const dom = new JSDOM(searchPage(), {
    url: "https://janus.example/search",
    runScripts: "outside-only",
  });
  patchHtmlDialogElement(dom.window);
  dom.window.eval(dialogModules());
  const click = (element) =>
    element.dispatchEvent(new dom.window.MouseEvent("click", { bubbles: true, cancelable: true }));
  const emit = (type, detail) =>
    dom.window.document.dispatchEvent(new dom.window.CustomEvent(type, { bubbles: true, detail }));
  return { dom, window: dom.window, click, emit };
}

test("custom item dialog opens via commandfor, resets on close, and restores trigger focus", () => {
  const { dom, window, click } = openPage();
  const opener = window.document.getElementById("open-custom");
  const title = window.document.getElementById("custom-item-title");
  opener.focus();

  click(opener);
  const dialog = window.document.getElementById("custom-item-dialog");
  assert.equal(dialog.open, true);
  assert.equal(window.document.activeElement.id, "custom-item-title");

  title.value = "Stale";
  window.document.getElementById("custom-item-year-error").textContent = "Invalid year";
  dialog.requestClose();
  assert.equal(dialog.open, false);
  assert.equal(title.value, "");
  assert.equal(window.document.getElementById("custom-item-year-error").textContent, "");
  assert.equal(window.document.activeElement.id, "open-custom");
  dom.window.close();
});

test("validation swap keeps dialog open and focuses invalid year", () => {
  const { dom, window, click, emit } = openPage();
  click(window.document.getElementById("open-custom"));
  const form = window.document.getElementById("custom-item-form");
  const replacement = form.cloneNode(true);
  const year = replacement.querySelector("#custom-item-year");
  year.value = "2026-02-30";
  year.setAttribute("aria-invalid", "true");
  year.setAttribute("aria-describedby", "custom-item-year-error");
  replacement.querySelector("#custom-item-year-error").textContent =
    "Release date must be a valid calendar date.";
  form.replaceWith(replacement);

  emit("htmx:afterSwap", { target: replacement });
  assert.equal(window.document.getElementById("custom-item-dialog").open, true);
  assert.equal(window.document.activeElement.id, "custom-item-year");
  dom.window.close();
});

test("creating a custom item closes directly without a second dialog and restores opener focus", () => {
  const { dom, window, click, emit } = openPage();
  const opener = window.document.getElementById("open-custom");
  opener.focus();
  click(opener);

  const customForm = window.document.getElementById("custom-item-form");
  window.document.getElementById("custom-item-title").value = "Local Screening";
  assert.equal(customForm.checkValidity(), true);

  emit("dialog-close", { value: "#custom-item-dialog" });
  assert.equal(window.document.getElementById("custom-item-dialog").open, false);
  assert.equal(window.document.getElementById("search-dialog").open, false);
  assert.equal(window.document.activeElement.id, "open-custom");
  dom.window.close();
});

test("search detail opens with anticipated watchlist already valid for immediate submit", () => {
  const { dom, window, emit } = openPage();
  const searchDialog = window.document.getElementById("search-dialog");
  searchDialog.innerHTML = detailFragment();
  emit("dialog-open", { value: "#search-dialog" });

  assert.equal(searchDialog.open, true);
  assert.equal(window.document.getElementById("search-add-form").checkValidity(), true);

  emit("dialog-close", { value: "#search-dialog" });
  assert.equal(searchDialog.open, false);
  dom.window.close();
});

test("in-flight htmx-request blocks cancel on custom item dialog", () => {
  const { dom, window, click } = openPage();
  click(window.document.getElementById("open-custom"));
  const dialog = window.document.getElementById("custom-item-dialog");
  const pending = window.document.getElementById("custom-item-pending");

  pending.classList.add("htmx-request");
  dialog.requestClose();
  assert.equal(dialog.open, true);

  pending.classList.remove("htmx-request");
  dialog.requestClose();
  assert.equal(dialog.open, false);
  dom.window.close();
});

test("search detail template uses collapsible disclosure, server-searchable radio list, and CSS :has() without search-dialog.js", () => {
  const detail = fs.readFileSync(path.join(root, "templates/search-detail.html"), "utf8");
  const css = fs.readFileSync(path.join(root, "static/search.css"), "utf8");
  assert.ok(detail.includes('class="search-watchlist-picker"'));
  assert.ok(detail.includes('hx-get="/search/watchlists'));
  assert.ok(detail.includes('form="search-watchlist-filter"'));
  assert.ok(css.includes('input[name="watchlistId"][data-order="custom"]:checked'));
  assert.ok(!fs.existsSync(path.join(root, "static/search-dialog.js")));
  assert.ok(!fs.existsSync(path.join(root, "static/search-watchlist-combobox.js")));
});
