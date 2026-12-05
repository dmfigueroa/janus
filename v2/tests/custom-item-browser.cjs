const { test } = require("node:test");
const assert = require("node:assert/strict");
const { JSDOM } = require("jsdom");
const fs = require("node:fs");
const path = require("node:path");
const { patchHtmlDialogElement } = require("./jsdom-polyfills.cjs");
const { source } = require("./dialog-browser-modules.cjs");
const root = path.resolve(__dirname, "..");

function searchPage() {
  return `
    <div id="search-screen">
      <section id="search-results">
        <button id="open-custom" type="button" data-custom-item-open>Create Custom Item</button>
      </section>
      <dialog id="search-dialog" class="dialog" closedby="any" aria-labelledby="search-dialog-title">
        <h2 id="search-dialog-title" class="visually-hidden">Media details</h2>
      </dialog>
      <dialog id="custom-item-dialog" class="dialog" closedby="any" aria-labelledby="custom-item-dialog-title" data-custom-item-dialog>
        <h2 id="custom-item-dialog-title">Add custom item</h2>
        <form id="custom-item-form" method="post" action="/search/custom" hx-post="/search/custom" hx-target="#custom-item-form" hx-swap="outerHTML">
          <input id="custom-item-title" name="title" type="text" value="" required autofocus />
          <p id="custom-item-title-error" role="alert"></p>
          <select id="custom-item-type" name="mediaType">
            <option value="movie" selected>Movie</option>
            <option value="book">Book</option>
          </select>
          <input id="custom-item-year" name="year" type="text" value="" />
          <p id="custom-item-year-error" role="alert"></p>
          <textarea id="custom-item-overview" name="overview"></textarea>
          <p id="custom-item-form-error" role="alert"></p>
          <span id="custom-item-pending" class="htmx-indicator" role="status">Creating…</span>
          <button type="button" commandfor="custom-item-dialog" command="request-close">Cancel</button>
          <button type="submit">Create item</button>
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
      <form class="search-add-form" hx-post="/search/add">
        <input type="hidden" name="provider" value="custom" />
        <input type="hidden" name="providerId" value="custom-11111111-1111-4111-8111-111111111111" />
        <input type="hidden" name="mediaType" value="movie" />
        <input type="hidden" name="title" value="Local Screening" />
        <input type="hidden" name="releaseDate" value="2026-05-14" />
        <div class="search-watchlist" data-watchlist-combobox>
          <label class="search-add-label" for="search-watchlist-input">Watchlist</label>
          <input type="hidden" id="search-watchlist" name="watchlistId" value="" data-watchlist-value data-order="" />
          <input id="search-watchlist-input" type="text" role="combobox" data-watchlist-input value="" />
          <span class="search-watchlist-indicators">
            <button type="button" data-watchlist-clear aria-label="Clear watchlist" hidden>Clear</button>
            <button type="button" data-watchlist-trigger aria-label="Open watchlist list">Open</button>
          </span>
          <ul id="search-watchlist-listbox" role="listbox" data-watchlist-listbox hidden>
            <li role="option" id="opt-42" data-value="42" data-order="release" aria-selected="false">Release Queue</li>
            <li role="option" id="opt-41" data-value="41" data-order="custom" aria-selected="false">Custom Queue</li>
          </ul>
          <p data-watchlist-empty hidden>No watchlists match.</p>
        </div>
        <fieldset id="search-insertion" data-custom="false" hidden disabled>
          <label><input type="radio" name="insertionPosition" value="beginning" /> Beginning</label>
          <label><input type="radio" name="insertionPosition" value="end" /> End</label>
        </fieldset>
        <button type="submit" class="search-add-submit" disabled>Add</button>
      </form>
    </div>`;
}

function installSearchModules(window) {
  window.matchMedia = () => ({ matches: true });
  const combobox = fs
    .readFileSync(path.join(root, "static/search-watchlist-combobox.js"), "utf8")
    .replaceAll(/^export /gm, "");
  const dialog = source("static/search-dialog.js");
  const notification = `const showNotification = (() => {\n${source("static/notification.js")}\nreturn showNotification;\n})();`;
  window.eval(`${notification}\n${combobox}\n${dialog}`);
}

function openPage() {
  const dom = new JSDOM(searchPage(), {
    url: "https://janus.example/search",
    runScripts: "outside-only",
  });
  patchHtmlDialogElement(dom.window);
  installSearchModules(dom.window);
  const click = (element) =>
    element.dispatchEvent(new dom.window.MouseEvent("click", { bubbles: true, cancelable: true }));
  const emit = (type, detail) =>
    dom.window.document.dispatchEvent(new dom.window.CustomEvent(type, { bubbles: true, detail }));
  return { dom, window: dom.window, click, emit };
}

test("custom item dialog opens cleanly, resets stale state, and restores trigger focus on cancel", () => {
  const { dom, window, click } = openPage();
  const opener = window.document.getElementById("open-custom");
  window.document.getElementById("custom-item-title").value = "Stale";
  window.document.getElementById("custom-item-title-error").textContent = "Title is required.";
  opener.focus();

  click(opener);
  const dialog = window.document.getElementById("custom-item-dialog");
  assert.equal(dialog.open, true);
  assert.equal(window.document.getElementById("custom-item-title").value, "");
  assert.equal(window.document.getElementById("custom-item-title-error").textContent, "");
  assert.equal(window.document.activeElement.id, "custom-item-title");

  dialog.requestClose();
  assert.equal(dialog.open, false);
  assert.equal(window.document.activeElement.id, "open-custom");
  dom.window.close();
});

test("validation swap keeps dialog open, focuses invalid year, and typing clears the error", () => {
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

  const activeYear = window.document.getElementById("custom-item-year");
  activeYear.value = "2026";
  activeYear.dispatchEvent(new window.Event("input", { bubbles: true }));
  assert.equal(activeYear.hasAttribute("aria-invalid"), false);
  assert.equal(window.document.getElementById("custom-item-year-error").textContent, "");
  dom.window.close();
});

test("creating a custom item hands off to the detail sheet, syncs custom order, announces success, and restores opener focus", () => {
  const { dom, window, click, emit } = openPage();
  const opener = window.document.getElementById("open-custom");
  opener.focus();
  click(opener);

  const searchDialog = window.document.getElementById("search-dialog");
  searchDialog.innerHTML = detailFragment();
  emit("custom-item-created", {});
  emit("htmx:afterSwap", { target: searchDialog });

  assert.equal(window.document.getElementById("custom-item-dialog").open, false);
  assert.equal(searchDialog.open, true);
  assert.equal(window.document.getElementById("search-insertion").hidden, true);
  assert.equal(window.document.querySelector(".search-add-submit").disabled, true);

  const customOption = window.document.getElementById("opt-41");
  customOption.dispatchEvent(
    new window.MouseEvent("mousedown", { bubbles: true, cancelable: true }),
  );
  assert.equal(window.document.getElementById("search-watchlist").value, "41");
  assert.equal(window.document.getElementById("search-insertion").hidden, false);
  assert.equal(window.document.querySelector(".search-add-submit").disabled, false);
  const clear = window.document.querySelector("[data-watchlist-clear]");
  assert.equal(clear.hidden, false);

  clear.dispatchEvent(new window.MouseEvent("click", { bubbles: true, cancelable: true }));
  assert.equal(window.document.getElementById("search-watchlist").value, "");
  assert.equal(window.document.getElementById("search-insertion").hidden, true);
  assert.equal(window.document.querySelector(".search-add-submit").disabled, true);
  assert.equal(clear.hidden, true);

  emit("search-added", { message: "Added to watchlist" });
  assert.equal(searchDialog.open, false);
  assert.equal(window.document.getElementById("notification").hidden, false);
  assert.equal(window.document.getElementById("notification").textContent, "Added to watchlist");
  assert.equal(window.document.activeElement.id, "open-custom");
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

test("transport failure on custom item submit shows alert inside the open modal dialog", () => {
  const { dom, window, click, emit } = openPage();
  click(window.document.getElementById("open-custom"));
  const form = window.document.getElementById("custom-item-form");
  emit("htmx:responseError", { elt: form });
  assert.equal(
    window.document.getElementById("custom-item-form-error").textContent,
    "Unable to create custom item. Please try again.",
  );
  dom.window.close();
});
