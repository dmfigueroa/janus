const { test } = require("node:test");
const assert = require("node:assert/strict");
const {
  card,
  dialogForm,
  page,
  readBody,
  selectBoth,
  settled,
  withPage,
} = require("./watchlist-merge-harness.cjs");

const read = (page, expression) => page.evaluate(expression);

test("selection survives a browse swap and the merge control stays disabled under two", async () => {
  await withPage(
    (request, response) => {
      const cards = request.url.includes("query=Alpha")
        ? card(41, "Alpha")
        : `${card(41, "Alpha")}${card(42, "Beta")}`;
      response.writeHead(200, { "content-type": "text/html" }).end(page(cards));
    },
    async (page) => {
      await read(page, () => document.querySelector("[data-merge-enter]").click());
      assert.deepEqual(
        await read(page, () => ({
          title: document.querySelector("[data-merge-title]").textContent,
          openDisabled: document.querySelector("[data-merge-open]").disabled,
          hintHidden: document.querySelector("[data-merge-hint]").hidden,
        })),
        { title: "0 selected", openDisabled: true, hintHidden: false },
      );
      await read(page, () => document.querySelector('.merge-toggle-input[value="41"]').click());
      assert.equal(
        await read(page, () => document.querySelector("[data-merge-open]").disabled),
        true,
      );
      await read(page, () => document.querySelector('.merge-toggle-input[value="42"]').click());
      assert.equal(
        await read(page, () => document.querySelector("[data-merge-title]").textContent),
        "2 selected",
      );
      assert.equal(
        await read(page, () => document.querySelector("[data-merge-open]").disabled),
        false,
      );

      const swapped = settled(page, "watchlist-browse");
      await read(page, () => {
        document.querySelector("#query").value = "Alpha";
        document.querySelector("#watchlist-search").requestSubmit();
      });
      await swapped;
      assert.deepEqual(
        await read(page, () => ({
          checked: document.querySelector('.merge-toggle-input[value="41"]').checked,
          title: document.querySelector("[data-merge-title]").textContent,
          selecting: document.querySelector("watchlist-merge").hasAttribute("data-selecting"),
        })),
        { checked: true, title: "2 selected", selecting: true },
      );

      await read(page, () => document.querySelector("[data-merge-cancel]").click());
      assert.deepEqual(
        await read(page, () => ({
          title: document.querySelector("[data-merge-title]").textContent,
          enterHidden: document.querySelector("[data-merge-enter]").hidden,
          selecting: document.querySelector("watchlist-merge").hasAttribute("data-selecting"),
        })),
        { title: "My Lists", enterHidden: false, selecting: false },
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
    async (page) => {
      await selectBoth(page);
      const openDialog = async () => {
        const opened = settled(page, "watchlist-merge-form");
        await read(page, () => document.querySelector("[data-merge-open]").click());
        await opened;
      };
      await openDialog();
      assert.equal(await read(page, () => document.querySelectorAll("[data-merge-row]").length), 2);
      await read(page, () => document.querySelector("[command='request-close']").click());
      assert.equal(
        await read(page, () => document.getElementById("watchlist-merge-dialog").open),
        false,
      );
      await openDialog();
      assert.deepEqual(seen, [
        { method: "GET", ids: ["41", "42"] },
        { method: "GET", ids: ["41", "42"] },
      ]);
      assert.equal(await read(page, () => document.querySelectorAll("[data-merge-row]").length), 2);
      assert.equal(
        await read(page, () => document.getElementById("watchlist-merge-dialog").open),
        true,
      );
      assert.deepEqual(
        await read(page, () => ({
          loaderGet: document.getElementById("watchlist-merge-loader").getAttribute("hx-get"),
          loaderPost: document.getElementById("watchlist-merge-loader").hasAttribute("hx-post"),
          formPost: document.getElementById("watchlist-merge-form").getAttribute("hx-post"),
        })),
        { loaderGet: "/watchlists/merge", loaderPost: false, formPost: "/watchlists/merge" },
      );
    },
  );
});
