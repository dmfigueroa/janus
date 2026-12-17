const { test } = require("node:test");
const assert = require("node:assert/strict");
const { JSDOM } = require("jsdom");
const { evalDialogEntry } = require("./dialog-browser-modules.cjs");

function pickerMarkup() {
  return `
    <form id="search-add-form">
      <details class="search-watchlist-picker" open>
        <summary class="search-watchlist-summary">
          <span class="search-target-label">
            <span class="search-target-default">
              Adding to <strong data-search-target-name>First List</strong>
            </span>
          </span>
        </summary>
        <div id="search-watchlist-options" role="radiogroup">
          <label class="search-watchlist-option" id="opt-1">
            <input type="radio" name="watchlistId" value="42" data-anticipated checked />
            <span>First List</span>
          </label>
          <label class="search-watchlist-option" id="opt-2">
            <input type="radio" name="watchlistId" value="41" />
            <span>Second List</span>
          </label>
        </div>
      </details>
    </form>`;
}

function openPicker() {
  const dom = new JSDOM(pickerMarkup(), {
    url: "https://janus.example/search",
    runScripts: "outside-only",
  });
  evalDialogEntry(dom.window, "static/search-picker.js");
  return { dom, window: dom.window };
}

test("pointer selection updates summary target name and collapses the picker", () => {
  const { dom, window } = openPicker();
  const picker = window.document.querySelector("details.search-watchlist-picker");
  const optionTwo = window.document.getElementById("opt-2");
  const radioTwo = optionTwo.querySelector("input");

  optionTwo.dispatchEvent(new window.Event("pointerdown", { bubbles: true }));
  radioTwo.checked = true;
  radioTwo.dispatchEvent(new window.Event("change", { bubbles: true }));

  assert.equal(picker.querySelector("[data-search-target-name]").textContent, "Second List");
  assert.equal(picker.dataset.targetSynced, "true");
  assert.equal(picker.open, false);
  dom.window.close();
});

test("keyboard radio change updates summary target name without collapsing the picker", () => {
  const { dom, window } = openPicker();
  const picker = window.document.querySelector("details.search-watchlist-picker");
  const radioTwo = window.document.querySelector('#opt-2 input[name="watchlistId"]');

  radioTwo.checked = true;
  radioTwo.dispatchEvent(new window.Event("change", { bubbles: true }));

  assert.equal(picker.querySelector("[data-search-target-name]").textContent, "Second List");
  assert.equal(picker.dataset.targetSynced, "true");
  assert.equal(picker.open, true);
  dom.window.close();
});

test("pointer clicking the already-selected option collapses the picker", () => {
  const { dom, window } = openPicker();
  const picker = window.document.querySelector("details.search-watchlist-picker");
  const optionOne = window.document.getElementById("opt-1");

  optionOne.dispatchEvent(new window.MouseEvent("click", { bubbles: true, detail: 1 }));

  assert.equal(picker.open, false);
  dom.window.close();
});
