const { test } = require("node:test");
const assert = require("node:assert/strict");

const {
  card,
  dialogForm,
  page,
  readBody,
  selectBoth,
  settled,
  shell,
  withPage,
} = require("./watchlist-merge-harness.cjs");

test("selection survives a browse swap and the merge control stays disabled under two", async () => {
  await withPage(
    (request, response) => {
      const cards = request.url.includes("query=Alpha")
        ? card(41, "Alpha")
        : `${card(41, "Alpha")}${card(42, "Beta")}`;
      response.writeHead(200, { "content-type": "text/html" }).end(page(cards));
    },
    async (_win, doc) => {
      const merge = doc.querySelector("watchlist-merge");
      doc.querySelector("[data-merge-enter]").click();
      assert.equal(doc.querySelector("[data-merge-title]").textContent, "0 selected");
      assert.equal(doc.querySelector("[data-merge-open]").disabled, true);
      assert.equal(doc.querySelector("[data-merge-hint]").hidden, false);
      doc.querySelector('.merge-toggle-input[value="41"]').click();
      assert.equal(doc.querySelector("[data-merge-open]").disabled, true);
      doc.querySelector('.merge-toggle-input[value="42"]').click();
      assert.equal(doc.querySelector("[data-merge-title]").textContent, "2 selected");
      assert.equal(doc.querySelector("[data-merge-open]").disabled, false);

      const swapped = settled(doc, (target) => target?.id === "watchlist-browse");
      doc.querySelector("#query").value = "Alpha";
      doc.querySelector("#watchlist-search").requestSubmit();
      await swapped;
      assert.equal(doc.querySelector('.merge-toggle-input[value="41"]').checked, true);
      assert.equal(doc.querySelector("[data-merge-title]").textContent, "2 selected");
      assert.equal(merge.hasAttribute("data-selecting"), true);

      doc.querySelector("[data-merge-cancel]").click();
      assert.equal(doc.querySelector("[data-merge-title]").textContent, "My Lists");
      assert.equal(doc.querySelector("[data-merge-enter]").hidden, false);
      assert.equal(merge.hasAttribute("data-selecting"), false);
    },
  );
});

test("dialog reorders, keeps a failed draft, locks pending controls, and reconciles success", async () => {
  let failOnce = true;
  let posted = "";
  let release;
  const gate = new Promise((resolve) => {
    release = resolve;
  });
  await withPage(
    async (request, response) => {
      const url = new URL(request.url, "http://127.0.0.1");
      if (request.method === "GET" && url.pathname === "/watchlists/merge") {
        response.writeHead(200, { "content-type": "text/html" }).end(dialogForm());
        return;
      }
      if (request.method === "POST") {
        posted = await new Promise((resolve) => {
          let body = "";
          request.on("data", (chunk) => (body += chunk)).on("end", () => resolve(body));
        });
        if (failOnce) {
          failOnce = false;
          response.writeHead(200, { "content-type": "text/html" }).end(dialogForm("Queue"));
          return;
        }
        await gate;
        response
          .writeHead(200, {
            "content-type": "text/html",
            "hx-trigger": '{"merge-finished":true,"watchlist-saved":{"mode":"merge"}}',
          })
          .end(shell);
        return;
      }
      const cards = posted ? card(44, "Queue") : `${card(41, "Alpha")}${card(42, "Beta")}`;
      response.writeHead(200, { "content-type": "text/html" }).end(page(cards));
    },
    async (win, doc) => {
      selectBoth(doc);
      const opened = settled(doc, (target) => target?.id === "watchlist-merge-form");
      doc.querySelector("[data-merge-open]").click();
      await opened;
      const dialog = doc.getElementById("watchlist-merge-dialog");
      assert.equal(dialog.open, true);
      doc.querySelector('[aria-label="Move Alpha down"]').click();
      const rows = [...doc.querySelectorAll("[data-merge-row]")].map(
        (row) => row.dataset.watchlistId,
      );
      assert.deepEqual(rows, ["42", "41"]);
      assert.equal(doc.querySelector('[aria-label="Move Beta up"]').disabled, true);

      doc.querySelector("#watchlist-merge-form").requestSubmit();
      assert.equal(
        doc.querySelector("[data-merge-error]").textContent,
        "Please enter a name for the new watchlist",
      );
      assert.equal(dialog.open, true);

      doc.querySelector("#new-watchlist-name").value = "Queue";
      doc.querySelector('input[value="new"]').checked = false;
      doc.querySelector('input[value="existing"]').checked = true;
      doc.querySelector("#merge-target-watchlist").value = "";
      doc
        .querySelector("#watchlist-merge-form")
        .dispatchEvent(new win.Event("change", { bubbles: true }));
      doc.querySelector("#watchlist-merge-form").requestSubmit();
      assert.equal(
        doc.querySelector("[data-merge-error]").textContent,
        "Please select a target watchlist",
      );

      doc.querySelector('input[value="existing"]').checked = false;
      doc.querySelector('input[value="new"]').checked = true;
      const failed = settled(doc, (target) => target?.id === "watchlist-merge-form");
      doc.querySelector("#watchlist-merge-form").requestSubmit();
      await failed;
      assert.equal(doc.querySelector("#new-watchlist-name").value, "Queue");
      assert.equal(dialog.open, true);
      assert.match(posted, /sourceWatchlistIds=42/);

      const pending = settled(doc);
      doc.querySelector("#watchlist-merge-form").requestSubmit();
      await new Promise((resolve) => win.setTimeout(resolve, 20));
      assert.equal(doc.querySelector("[data-merge-footer]").getAttribute("aria-busy"), "true");
      assert.equal(dialog.getAttribute("closedby"), "none");
      const pendingControls = [
        ...doc.querySelectorAll(
          "#watchlist-merge-form input, #watchlist-merge-form button, #watchlist-merge-form select",
        ),
      ];
      assert.equal(pendingControls.length, 13);
      assert.ok(pendingControls.every((control) => control.disabled));
      release();
      await pending;
      assert.equal(dialog.open, false);
      assert.equal(doc.querySelector("[data-merge-title]").textContent, "My Lists");
      assert.equal(
        doc.getElementById("notification").textContent,
        "Watchlists merged successfully",
      );
    },
  );
});

test("reopening the merge dialog after cancel GETs the selected ids", async () => {
  const seen = [];
  await withPage(
    async (request, response) => {
      const url = new URL(request.url, "http://127.0.0.1");
      const body = await readBody(request);
      if (url.pathname !== "/watchlists/merge") {
        response
          .writeHead(200, { "content-type": "text/html" })
          .end(page(`${card(41, "Alpha")}${card(42, "Beta")}`));
        return;
      }
      const ids =
        request.method === "GET"
          ? url.searchParams.getAll("ids")
          : new URLSearchParams(body).getAll("ids");
      seen.push({ method: request.method, ids });
      const populated = request.method === "GET" && ids.join(",") === "41,42";
      const html = populated
        ? dialogForm()
        : `<form id="watchlist-merge-form" data-merge-loaded></form>`;
      response.writeHead(200, { "content-type": "text/html" }).end(html);
    },
    async (_win, doc) => {
      selectBoth(doc);
      const openDialog = async () => {
        const opened = settled(doc, (target) => target?.id === "watchlist-merge-form");
        doc.querySelector("[data-merge-open]").click();
        await opened;
      };
      await openDialog();
      assert.equal(doc.querySelectorAll("[data-merge-row]").length, 2);
      doc.querySelector("[command='request-close']").click();
      assert.equal(doc.getElementById("watchlist-merge-dialog").open, false);
      await openDialog();
      assert.deepEqual(seen, [
        { method: "GET", ids: ["41", "42"] },
        { method: "GET", ids: ["41", "42"] },
      ]);
      assert.equal(doc.querySelectorAll("[data-merge-row]").length, 2);
      assert.equal(doc.getElementById("watchlist-merge-dialog").open, true);
      const loader = doc.getElementById("watchlist-merge-loader");
      assert.equal(loader.getAttribute("hx-get"), "/watchlists/merge");
      assert.equal(loader.hasAttribute("hx-post"), false);
      assert.equal(
        doc.getElementById("watchlist-merge-form").getAttribute("hx-post"),
        "/watchlists/merge",
      );
    },
  );
});
