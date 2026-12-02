const { test } = require("node:test");
const assert = require("node:assert/strict");
const { JSDOM } = require("jsdom");
const {
  evalStaticModule,
  patchCssEscape,
  patchHtmlDialogElement,
} = require("./jsdom-polyfills.cjs");

function dialogPage() {
  return `
    <button id="opener" type="button" data-watchlist-dialog-open="create" data-watchlist-dialog-trigger="tile">Create watchlist</button>
    <button id="floating" type="button" data-watchlist-dialog-open="create" data-watchlist-dialog-trigger="floating">Create watchlist</button>
    <span id="watchlist-refresh" hidden></span>
    <p id="notification" role="status" aria-live="polite" hidden></p>
    <watchlist-dialog>
      <dialog id="watchlist-dialog" closedby="any" aria-labelledby="watchlist-dialog-title" data-watchlist-dialog>
        <header><h2 id="watchlist-dialog-title">Create watchlist</h2></header>
        <form id="watchlist-form" hx-post="/v2/watchlists" hx-target="#watchlist-form" hx-swap="outerHTML" hx-disabled-elt="#watchlist-dialog button" hx-indicator="#watchlist-form-pending">
          <label for="watchlist-name">Name</label>
          <input id="watchlist-name" name="name" value="" autofocus />
          <textarea id="watchlist-description" name="description"></textarea>
          <input type="radio" name="itemOrderMode" value="release" checked />
          <input type="radio" name="itemOrderMode" value="custom" />
          <p id="watchlist-form-error" role="alert"></p>
          <span id="watchlist-form-pending" class="htmx-indicator" role="status">Saving…</span>
          <button type="button" commandfor="watchlist-dialog" command="request-close" data-watchlist-dialog-close>Cancel</button>
          <button type="submit">Create watchlist</button>
        </form>
      </dialog>
    </watchlist-dialog>`;
}

function openPage() {
  const dom = new JSDOM(dialogPage(), {
    url: "https://janus.example/v2/watchlists",
    runScripts: "outside-only",
  });
  const { window } = dom;
  patchCssEscape(window);
  patchHtmlDialogElement(window);
  evalStaticModule(window, "watchlist-dialog.js");
  const click = (element) =>
    element.dispatchEvent(new window.MouseEvent("click", { bubbles: true, cancelable: true }));
  const emit = (type, detail) =>
    window.document.dispatchEvent(new window.CustomEvent(type, { bubbles: true, detail }));
  return { dom, window, click, emit };
}

test("create dialog opens with native autofocus and restores the trigger on cancel", () => {
  const { dom, window, click } = openPage();
  const opener = window.document.getElementById("opener");
  opener.focus();
  click(opener);
  const dialog = window.document.getElementById("watchlist-dialog");
  assert.equal(dialog.open, true);
  assert.equal(window.document.activeElement.id, "watchlist-name");

  dialog.requestClose();
  assert.equal(dialog.open, false);
  assert.equal(window.document.activeElement.id, "opener");
  dom.window.close();
});

test("saving closes the dialog and announces the v1 success message", () => {
  const { dom, window, click, emit } = openPage();
  const opener = window.document.getElementById("opener");
  opener.focus();
  click(opener);
  window.document.getElementById("watchlist-name").value = "Created locally";
  window.document.getElementById("watchlist-form-pending").classList.add("htmx-request");

  emit("watchlist-saved", { mode: "create", message: "Watchlist created successfully" });
  assert.equal(window.document.getElementById("watchlist-dialog").open, false);
  const notification = window.document.getElementById("notification");
  assert.equal(notification.hasAttribute("hidden"), false);
  assert.equal(notification.textContent, "Watchlist created successfully");
  assert.equal(window.document.activeElement.id, "opener");
  dom.window.close();
});

test("dialog validation swaps refocus the autofocused field", () => {
  const { dom, window, click, emit } = openPage();
  const opener = window.document.getElementById("opener");
  opener.focus();
  click(opener);
  const form = window.document.getElementById("watchlist-form");
  const replacement = form.cloneNode(true);
  replacement.querySelector("#watchlist-form-error").textContent = "Name is required";
  form.replaceWith(replacement);
  emit("htmx:afterSwap", { target: replacement });
  assert.equal(window.document.activeElement.id, "watchlist-name");
  assert.equal(
    window.document.getElementById("watchlist-form-error").textContent,
    "Name is required",
  );
  dom.window.close();
});

test("out-of-band form swaps do not steal focus while the dialog is closed", () => {
  const { dom, window, emit } = openPage();
  const opener = window.document.getElementById("opener");
  opener.focus();
  const form = window.document.getElementById("watchlist-form");
  const replacement = form.cloneNode(true);
  form.replaceWith(replacement);
  emit("htmx:afterSwap", { target: replacement });
  assert.equal(window.document.activeElement.id, "opener");
  dom.window.close();
});

test("in-flight htmx-request blocks cancel requests until completion", () => {
  const { dom, window, click } = openPage();
  const opener = window.document.getElementById("opener");
  opener.focus();
  click(opener);
  const dialog = window.document.getElementById("watchlist-dialog");
  const pending = window.document.getElementById("watchlist-form-pending");

  pending.classList.add("htmx-request");
  dialog.requestClose();
  assert.equal(dialog.open, true);

  pending.classList.remove("htmx-request");
  dialog.requestClose();
  assert.equal(dialog.open, false);
  dom.window.close();
});

test("refreshed results return focus to the control that opened the dialog", () => {
  const { dom, window, click, emit } = openPage();
  const floating = window.document.getElementById("floating");
  floating.focus();
  click(floating);
  emit("watchlist-saved", { mode: "create", message: "Watchlist created successfully" });
  emit("htmx:afterSettle", { target: { id: "watchlist-browse" } });
  assert.equal(window.document.activeElement.id, "floating");
  dom.window.close();
});

test("watchlist-dialog survives pagehide bfcache restoration and cleans up on abort", () => {
  const { dom, window, click } = openPage();
  window.dispatchEvent(new window.Event("pagehide"));
  const opener = window.document.getElementById("opener");
  click(opener);
  const dialog = window.document.getElementById("watchlist-dialog");
  assert.equal(dialog.open, true);

  const form = window.document.getElementById("watchlist-form");
  const pending = window.document.getElementById("watchlist-form-pending");
  const closeButton = dialog.querySelector("[data-watchlist-dialog-close]");
  pending.classList.add("htmx-request");
  closeButton.disabled = true;
  form.dispatchEvent(
    new window.CustomEvent("htmx:sendAbort", { bubbles: true, detail: { elt: form } }),
  );
  assert.equal(pending.classList.contains("htmx-request"), false);
  assert.equal(closeButton.disabled, false);
  dialog.requestClose();
  assert.equal(dialog.open, false);
  dom.window.close();
});

test("cancel and reopen restores committed defaults after validation swaps and refresh errors clear pending focus", () => {
  const { dom, window, click, emit } = openPage();
  const opener = window.document.getElementById("opener");
  const floating = window.document.getElementById("floating");
  click(opener);
  const form = window.document.getElementById("watchlist-form");
  const rejected = form.cloneNode(true);
  rejected.setAttribute("aria-describedby", "watchlist-form-error");
  rejected.querySelector("#watchlist-name").setAttribute("value", "Rejected draft");
  rejected.querySelector("#watchlist-name").setAttribute("aria-invalid", "true");
  rejected.querySelector("#watchlist-description").textContent = "Rejected notes";
  rejected.querySelector('input[value="custom"]').setAttribute("checked", "");
  rejected.querySelector('input[value="release"]').removeAttribute("checked");
  rejected.querySelector("#watchlist-form-error").textContent = "Server rejected";
  form.replaceWith(rejected);
  emit("htmx:afterSwap", { target: rejected });

  window.document.getElementById("watchlist-dialog").requestClose();
  click(opener);
  assert.equal(window.document.getElementById("watchlist-name").value, "");
  assert.equal(window.document.getElementById("watchlist-description").value, "");
  assert.equal(window.document.querySelector('input[value="release"]').checked, true);
  assert.equal(
    window.document.getElementById("watchlist-form").hasAttribute("aria-describedby"),
    false,
  );

  emit("watchlist-saved", { mode: 'create"]', message: "Saved" });
  const refresh = window.document.getElementById("watchlist-refresh");
  refresh.dispatchEvent(
    new window.CustomEvent("htmx:responseError", { bubbles: true, detail: { elt: refresh } }),
  );
  floating.focus();
  emit("htmx:afterSettle", { target: { id: "watchlist-browse" } });
  assert.equal(window.document.activeElement.id, "floating");

  // OOB refresh arriving while the dialog is open must still update committed defaults.
  click(opener);
  const refreshed = window.document.getElementById("watchlist-form").cloneNode(true);
  refreshed.querySelector("#watchlist-name").setAttribute("value", "Saved Server Name");
  refreshed.querySelector('input[value="custom"]').setAttribute("checked", "");
  refreshed.querySelector('input[value="release"]').removeAttribute("checked");
  window.document.getElementById("watchlist-form").replaceWith(refreshed);
  emit("htmx:oobAfterSwap", { target: refreshed });
  window.document.getElementById("watchlist-dialog").requestClose();
  click(opener);
  assert.equal(window.document.getElementById("watchlist-name").value, "Saved Server Name");
  assert.equal(window.document.querySelector('input[value="custom"]').checked, true);
  dom.window.close();
});
