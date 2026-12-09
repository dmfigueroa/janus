const { test } = require("node:test");
const assert = require("node:assert/strict");
const {
  dialogOpen,
  itemRow,
  pageDocument,
  readBody,
  removeFormHtml,
  sendHtml,
  sendRemoved,
  submit,
  watchlistSettled,
  withHtmxPage,
} = require("./item-remove-harness.cjs");

const ITEM_FORM = removeFormHtml(
  "/watchlists/41/items/101/remove",
  "Remove episode?",
  "This will remove <strong>Episode 1</strong> from this watchlist.",
  "Remove episode",
  "Failed to remove item",
);
const PARENT_FORM = removeFormHtml(
  "/watchlists/41/items/101/remove-parent",
  "Remove show?",
  "This will remove 2 items from A Show, including 1 watched.",
  "Remove show",
  "Failed to remove group",
  "show-1",
);

test("item removal focuses Cancel, recovers from failed save, retries, and focuses next row", async () => {
  let failOnce = true;
  let removed = false;
  let detailLoads = 0;
  await withHtmxPage(
    {
      "GET /watchlists/41?query=ep": (_req, res) => {
        detailLoads += 1;
        const rows = removed
          ? itemRow(103, "Episode 3", true)
          : `${itemRow(101, "Episode 1", true)}${itemRow(103, "Episode 3", true)}`;
        sendHtml(res, pageDocument(rows, "ep"));
      },
      "GET /watchlists/41/items/101/remove": (_req, res) => sendHtml(res, ITEM_FORM),
      "POST /watchlists/41/items/101/remove": (_req, res) => {
        if (failOnce) {
          failOnce = false;
          return res
            .writeHead(500, { "x-janus-message": "Failed to remove item" })
            .end("Failed to remove item");
        }
        removed = true;
        sendRemoved(res, {
          watchlistId: 41,
          watchlistItemId: 101,
          removedCount: 1,
          message: "Removed item from watchlist.",
        });
      },
    },
    "/watchlists/41?query=ep",
    async (page) => {
      await page.evaluate(() =>
        document.querySelector('[data-item-remove-open="item"][data-item-remove-id="101"]').click(),
      );
      await page.waitForFunction(
        () => document.getElementById("item-remove-dialog")?.open === true,
      );
      assert.equal(await dialogOpen(page), true);
      assert.equal(
        await page.evaluate(() => document.activeElement.hasAttribute("data-item-remove-cancel")),
        true,
      );

      await submit(page);
      await page.waitForFunction(
        () =>
          document.querySelector("[data-item-remove-error]")?.textContent ===
          "Failed to remove item",
      );
      assert.equal(await dialogOpen(page), true);
      assert.deepEqual(
        await page.evaluate(() => ({
          requestErrorHidden: document.getElementById("request-error").hidden,
          footerBusy: document.querySelector("[data-item-remove-footer]").hasAttribute("aria-busy"),
        })),
        { requestErrorHidden: true, footerBusy: false },
      );

      const refreshed = watchlistSettled(page);
      await submit(page);
      await refreshed;
      assert.deepEqual(
        await page.evaluate(() => ({
          open: document.getElementById("item-remove-dialog").open,
          removed: document.querySelector('[data-item-id="101"]') === null,
          notification: document.getElementById("notification").textContent,
          query: document.getElementById("query").value,
          focus: document.activeElement.getAttribute("data-item-actions-trigger"),
        })),
        {
          open: false,
          removed: true,
          notification: "Removed item from watchlist.",
          query: "ep",
          focus: "103",
        },
      );
      assert.ok(detailLoads >= 2);
    },
  );
});

test("parent removal sends parentId, preserves expanded watched run, and blocks cancel while pending", async () => {
  let parentRemoved = false;
  const bodies = [];
  const watchedRun = `<details class="watched-run"><summary>1 watched</summary>${itemRow(105, "Watched Keep", false)}</details>`;
  await withHtmxPage(
    {
      "GET /watchlists/41": (_req, res) =>
        sendHtml(
          res,
          pageDocument(parentRemoved ? watchedRun : `${itemRow(101, "Pilot", true)}${watchedRun}`),
        ),
      "GET /watchlists/41/items/101/remove-parent": (_req, res) => sendHtml(res, PARENT_FORM),
      "POST /watchlists/41/items/101/remove-parent": async (req, res) => {
        bodies.push(await readBody(req));
        parentRemoved = true;
        sendRemoved(res, {
          watchlistId: 41,
          watchlistItemId: 101,
          parentId: "show-1",
          removedCount: 2,
          message: "Removed 2 items from watchlist.",
        });
      },
    },
    "/watchlists/41",
    async (page) => {
      await page.evaluate(() => {
        document.querySelector("details.watched-run").open = true;
      });
      await page.evaluate(() =>
        document
          .querySelector('[data-item-remove-open="parent"][data-item-remove-id="101"]')
          .click(),
      );
      await page.waitForFunction(
        () => document.getElementById("item-remove-dialog")?.open === true,
      );

      assert.equal(
        await page.evaluate(() => {
          const form = document.getElementById("item-remove-form");
          form.classList.add("htmx-request");
          const event = new Event("cancel", { cancelable: true });
          document.getElementById("item-remove-dialog").dispatchEvent(event);
          form.classList.remove("htmx-request");
          return event.defaultPrevented;
        }),
        true,
      );

      const refreshed = watchlistSettled(page);
      await submit(page);
      await refreshed;
      assert.deepEqual(
        await page.evaluate(() => ({
          open: document.getElementById("item-remove-dialog").open,
          removed: document.querySelector('[data-item-id="101"]') === null,
          notification: document.getElementById("notification").textContent,
          watchedOpen: document.querySelector("details.watched-run").open,
          focus: document.activeElement.getAttribute("data-item-actions-trigger"),
        })),
        {
          open: false,
          removed: true,
          notification: "Removed 2 items from watchlist.",
          watchedOpen: true,
          focus: "105",
        },
      );
      assert.deepEqual(bodies, ["parentId=show-1"]);
    },
  );
});
