const { test } = require("node:test");
const assert = require("node:assert/strict");
const { loadModule, openPage } = require("./playwright-session.cjs");

function dialogPage() {
  return `
    <a id="opener" href="#" role="button" data-watchlist-dialog-open="create" data-watchlist-dialog-trigger="tile">Create watchlist</a>
    <a id="floating" href="#" role="button" data-watchlist-dialog-open="create" data-watchlist-dialog-trigger="floating">Create watchlist</a>
    <p id="notification" role="status" aria-live="polite" hidden></p>
    <dialog id="watchlist-dialog" closedby="any" aria-labelledby="watchlist-dialog-title" data-watchlist-dialog>
      <header><h2 id="watchlist-dialog-title">Create watchlist</h2></header>
      <form id="watchlist-form" hx-post="/watchlists" hx-target="#watchlist-form" hx-swap="outerHTML" hx-disabled-elt="#watchlist-dialog button" hx-indicator="#watchlist-form-pending">
        <label for="watchlist-name">Name</label>
        <input id="watchlist-name" name="name" value="" autofocus />
        <textarea id="watchlist-description" name="description"></textarea>
        <p id="watchlist-form-error" role="alert"></p>
        <span id="watchlist-form-pending" class="htmx-indicator" role="status">Saving…</span>
        <button type="button" commandfor="watchlist-dialog" command="request-close" data-watchlist-dialog-close>Cancel</button>
        <button type="submit">Create watchlist</button>
      </form>
    </dialog>`;
}

async function openDialogPage() {
  const session = await openPage({
    markup: dialogPage(),
    respond: async (_request, response) => {
      response.writeHead(204);
      response.end();
    },
  });
  await loadModule(session.page, "/static/watchlist-dialog.js");
  return session;
}

function click(page, id) {
  return page.evaluate((id) => document.getElementById(id).click(), id);
}

function emit(page, type, detail) {
  return page.evaluate(
    ([type, detail]) => document.dispatchEvent(new CustomEvent(type, { bubbles: true, detail })),
    [type, detail],
  );
}

function activeId(page) {
  return page.evaluate(() => document.activeElement?.id ?? "");
}

function dialogOpen(page) {
  return page.evaluate(() => document.getElementById("watchlist-dialog").open);
}

test("create dialog opens with native autofocus and restores the trigger on cancel", async () => {
  const session = await openDialogPage();
  try {
    await session.page.evaluate(() => document.getElementById("opener").focus());
    await click(session.page, "opener");
    assert.equal(await dialogOpen(session.page), true);
    assert.equal(await activeId(session.page), "watchlist-name");

    await session.page.evaluate(() => document.getElementById("watchlist-dialog").requestClose());
    assert.equal(await dialogOpen(session.page), false);
    assert.equal(await activeId(session.page), "opener");
  } finally {
    await session.close();
  }
});

test("saving closes the dialog and announces the v1 success message", async () => {
  const session = await openDialogPage();
  try {
    await session.page.evaluate(() => document.getElementById("opener").focus());
    await click(session.page, "opener");
    await session.page.evaluate(() => {
      document.getElementById("watchlist-name").value = "Created locally";
      document.getElementById("watchlist-form-pending").classList.add("htmx-request");
    });

    await emit(session.page, "watchlist-saved", {
      mode: "create",
      message: "Watchlist created successfully",
    });
    assert.equal(await dialogOpen(session.page), false);
    const notification = await session.page.evaluate(() => {
      const element = document.getElementById("notification");
      return { hidden: element.hidden, text: element.textContent };
    });
    assert.equal(notification.hidden, false);
    assert.equal(notification.text, "Watchlist created successfully");
    assert.equal(await activeId(session.page), "opener");
  } finally {
    await session.close();
  }
});

test("a saved watchlist toast stays visible for css to dismiss", async () => {
  const session = await openDialogPage();
  try {
    await emit(session.page, "watchlist-saved", {
      mode: "create",
      message: "Watchlist created successfully",
    });
    const notification = await session.page.evaluate(() => {
      const element = document.getElementById("notification");
      return { hidden: element.hidden, text: element.textContent };
    });
    assert.equal(notification.hidden, false);
    assert.equal(notification.text, "Watchlist created successfully");
  } finally {
    await session.close();
  }
});

test("a swapped notice reveals the mounted toast without replacing it", async () => {
  const session = await openDialogPage();
  try {
    const swapped = await session.page.evaluate(() => {
      const notification = document.getElementById("notification");
      notification.hidden = true;
      notification.innerHTML =
        '<span class="notification-content" data-dismiss-ms="8000">Saved</span>';
      notification.dispatchEvent(new CustomEvent("htmx:oobAfterSwap", { bubbles: true }));
      return {
        hidden: notification.hidden,
        same: document.getElementById("notification") === notification,
      };
    });
    assert.equal(swapped.hidden, false);
    assert.equal(swapped.same, true);
  } finally {
    await session.close();
  }
});

test("dialog validation swaps refocus the autofocused field", async () => {
  const session = await openDialogPage();
  try {
    await session.page.evaluate(() => document.getElementById("opener").focus());
    await click(session.page, "opener");
    await session.page.evaluate(() => {
      const form = document.getElementById("watchlist-form");
      const replacement = form.cloneNode(true);
      replacement.querySelector("#watchlist-form-error").textContent = "Name is required";
      form.replaceWith(replacement);
      document.dispatchEvent(
        new CustomEvent("htmx:afterSwap", { bubbles: true, detail: { target: replacement } }),
      );
    });
    assert.equal(await activeId(session.page), "watchlist-name");
    assert.equal(
      await session.page.evaluate(
        () => document.getElementById("watchlist-form-error").textContent,
      ),
      "Name is required",
    );
  } finally {
    await session.close();
  }
});

test("out-of-band form swaps do not steal focus while the dialog is closed", async () => {
  const session = await openDialogPage();
  try {
    await session.page.evaluate(() => document.getElementById("opener").focus());
    await session.page.evaluate(() => {
      const form = document.getElementById("watchlist-form");
      const replacement = form.cloneNode(true);
      form.replaceWith(replacement);
      document.dispatchEvent(
        new CustomEvent("htmx:afterSwap", { bubbles: true, detail: { target: replacement } }),
      );
    });
    assert.equal(await activeId(session.page), "opener");
  } finally {
    await session.close();
  }
});

test("in-flight htmx-request blocks cancel requests until completion", async () => {
  const session = await openDialogPage();
  try {
    await session.page.evaluate(() => document.getElementById("opener").focus());
    await click(session.page, "opener");
    await session.page.evaluate(() => {
      document.getElementById("watchlist-form-pending").classList.add("htmx-request");
      document.getElementById("watchlist-dialog").requestClose();
    });
    assert.equal(await dialogOpen(session.page), true);

    await session.page.evaluate(() => {
      document.getElementById("watchlist-form-pending").classList.remove("htmx-request");
      document.getElementById("watchlist-dialog").requestClose();
    });
    assert.equal(await dialogOpen(session.page), false);
  } finally {
    await session.close();
  }
});

test("refreshed results return focus to the control that opened the dialog", async () => {
  const session = await openDialogPage();
  try {
    await session.page.evaluate(() => document.getElementById("floating").focus());
    await click(session.page, "floating");
    await emit(session.page, "watchlist-saved", {
      mode: "create",
      message: "Watchlist created successfully",
    });
    await emit(session.page, "htmx:afterSettle", { target: { id: "watchlist-browse" } });
    assert.equal(await activeId(session.page), "floating");
  } finally {
    await session.close();
  }
});
