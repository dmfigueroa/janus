const { test } = require("node:test");
const assert = require("node:assert/strict");
const { loadModule, openPage } = require("./playwright-session.cjs");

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
    <form class="search-add-form" hx-post="/search/add">
      <ul id="search-watchlist-options">
        <li><label><input class="visually-hidden" type="radio" name="watchlistId" value="42" data-order="release" required /> Release Queue</label></li>
        <li><label><input class="visually-hidden" type="radio" name="watchlistId" value="41" data-order="custom" required /> Custom Queue</label></li>
      </ul>
      <fieldset id="search-insertion"></fieldset>
      <button type="submit" class="search-add-submit">Add</button>
    </form>`;
}

async function openSearchPage() {
  const session = await openPage({
    markup: searchPage(),
    respond: async (_request, response) => {
      response.writeHead(204);
      response.end();
    },
  });
  await loadModule(session.page, "/static/search-dialog.js");
  return session;
}

const click = (page, id) => page.evaluate((id) => document.getElementById(id).click(), id);
const isOpen = (page, id) => page.evaluate((id) => document.getElementById(id).open, id);
const value = (page, id) => page.evaluate((id) => document.getElementById(id).value, id);
const text = (page, id) => page.evaluate((id) => document.getElementById(id).textContent, id);
const activeId = (page) => page.evaluate(() => document.activeElement?.id ?? "");

test("custom item dialog opens cleanly, resets stale state, and restores trigger focus on cancel", async () => {
  const session = await openSearchPage();
  try {
    await session.page.evaluate(() => {
      document.getElementById("custom-item-title").value = "Stale";
      document.getElementById("custom-item-title-error").textContent = "Title is required.";
      document.getElementById("open-custom").focus();
    });
    await click(session.page, "open-custom");
    assert.equal(await isOpen(session.page, "custom-item-dialog"), true);
    assert.equal(await value(session.page, "custom-item-title"), "");
    assert.equal(await text(session.page, "custom-item-title-error"), "");
    assert.equal(await activeId(session.page), "custom-item-title");

    await session.page.evaluate(() => document.getElementById("custom-item-dialog").requestClose());
    assert.equal(await isOpen(session.page, "custom-item-dialog"), false);
    assert.equal(await activeId(session.page), "open-custom");
  } finally {
    await session.close();
  }
});

test("validation swap keeps dialog open, focuses invalid year, and typing clears the error", async () => {
  const session = await openSearchPage();
  try {
    await click(session.page, "open-custom");
    await session.page.evaluate(() => {
      const form = document.getElementById("custom-item-form");
      const replacement = form.cloneNode(true);
      const year = replacement.querySelector("#custom-item-year");
      year.value = "2026-02-30";
      year.setAttribute("aria-invalid", "true");
      year.setAttribute("aria-describedby", "custom-item-year-error");
      replacement.querySelector("#custom-item-year-error").textContent =
        "Release date must be a valid calendar date.";
      form.replaceWith(replacement);
      document.dispatchEvent(
        new CustomEvent("htmx:afterSwap", { bubbles: true, detail: { target: replacement } }),
      );
    });
    assert.equal(await isOpen(session.page, "custom-item-dialog"), true);
    assert.equal(await activeId(session.page), "custom-item-year");

    await session.page.evaluate(() => {
      const year = document.getElementById("custom-item-year");
      year.value = "2026";
      year.dispatchEvent(new Event("input", { bubbles: true }));
    });
    assert.equal(
      await session.page.evaluate(() =>
        document.getElementById("custom-item-year").hasAttribute("aria-invalid"),
      ),
      false,
    );
    assert.equal(await text(session.page, "custom-item-year-error"), "");
  } finally {
    await session.close();
  }
});

test("creating a custom order item hands off to the detail sheet with a required native choice", async () => {
  const session = await openSearchPage();
  try {
    await session.page.evaluate(() => document.getElementById("open-custom").focus());
    await click(session.page, "open-custom");
    await session.page.evaluate((detail) => {
      const searchDialog = document.getElementById("search-dialog");
      searchDialog.innerHTML = detail;
      document.dispatchEvent(new CustomEvent("custom-item-created", { bubbles: true, detail: {} }));
      document.dispatchEvent(
        new CustomEvent("htmx:afterSwap", { bubbles: true, detail: { target: searchDialog } }),
      );
    }, detailFragment());

    assert.equal(await isOpen(session.page, "custom-item-dialog"), false);
    assert.equal(await isOpen(session.page, "search-dialog"), true);
    const choices = await session.page.evaluate(() => {
      const radios = [...document.querySelectorAll("input[name='watchlistId']")];
      return { count: radios.length, required: radios.every((radio) => radio.required) };
    });
    assert.deepEqual(choices, { count: 2, required: true });

    await session.page.evaluate(() =>
      document.dispatchEvent(
        new CustomEvent("search-added", {
          bubbles: true,
          detail: { message: "Added to watchlist" },
        }),
      ),
    );
    assert.equal(await isOpen(session.page, "search-dialog"), false);
    const notification = await session.page.evaluate(() => {
      const element = document.getElementById("notification");
      return { hidden: element.hidden, text: element.textContent };
    });
    assert.deepEqual(notification, { hidden: false, text: "Added to watchlist" });
    assert.equal(await activeId(session.page), "open-custom");
  } finally {
    await session.close();
  }
});

test("in-flight htmx-request blocks cancel on custom item dialog", async () => {
  const session = await openSearchPage();
  try {
    await click(session.page, "open-custom");
    await session.page.evaluate(() => {
      document.getElementById("custom-item-pending").classList.add("htmx-request");
      document.getElementById("custom-item-dialog").requestClose();
    });
    assert.equal(await isOpen(session.page, "custom-item-dialog"), true);

    await session.page.evaluate(() => {
      document.getElementById("custom-item-pending").classList.remove("htmx-request");
      document.getElementById("custom-item-dialog").requestClose();
    });
    assert.equal(await isOpen(session.page, "custom-item-dialog"), false);
  } finally {
    await session.close();
  }
});

test("transport failure on custom item submit shows alert inside the open modal dialog", async () => {
  const session = await openSearchPage();
  try {
    await click(session.page, "open-custom");
    await session.page.evaluate(() =>
      document.dispatchEvent(
        new CustomEvent("htmx:responseError", {
          bubbles: true,
          detail: { elt: document.getElementById("custom-item-form") },
        }),
      ),
    );
    assert.equal(
      await text(session.page, "custom-item-form-error"),
      "Unable to create custom item. Please try again.",
    );
  } finally {
    await session.close();
  }
});
