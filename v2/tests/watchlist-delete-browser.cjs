const { test } = require("node:test");
const assert = require("node:assert/strict");
const { NAME, formHtml, openDialog, withPage } = require("./watchlist-delete-harness.cjs");

const deleteFormRoute = {
  "GET /watchlists/41/delete?surface=detail": (_req, res) =>
    res.writeHead(200, { "content-type": "text/html" }).end(formHtml()),
};

test("delete stays disabled until the trimmed name matches, then reports copy success and failure", async () => {
  await withPage(deleteFormRoute, async (page) => {
    await page.evaluate(() => {
      window.__copyResult = Promise.resolve();
      Object.defineProperty(navigator, "clipboard", {
        configurable: true,
        value: { writeText: () => window.__copyResult },
      });
    });
    assert.equal(await openDialog(page), true);
    assert.deepEqual(
      await page.evaluate(() => ({
        disabled: document.querySelector("[data-watchlist-delete-submit]").disabled,
        activeIsInput:
          document.activeElement === document.getElementById("watchlist-delete-confirm"),
      })),
      { disabled: true, activeIsInput: true },
    );

    for (const [typed, disabled] of [
      [`  ${NAME}  `, false],
      [`${NAME}x`, true],
      [NAME, false],
    ]) {
      await page.evaluate((typed) => {
        const input = document.getElementById("watchlist-delete-confirm");
        input.value = typed;
        input.dispatchEvent(new Event("input", { bubbles: true }));
      }, typed);
      assert.equal(
        await page.evaluate(
          () => document.querySelector("[data-watchlist-delete-submit]").disabled,
        ),
        disabled,
      );
    }

    await page.evaluate(() => document.querySelector("[data-watchlist-delete-copy]").click());
    await page.waitForFunction(
      () =>
        document.querySelector("[data-watchlist-delete-copy-status]").textContent ===
        "Watchlist name copied",
    );

    await page.evaluate(() => {
      window.__copyResult = Promise.reject(new Error("denied"));
      document.querySelector("[data-watchlist-delete-copy]").click();
    });
    await page.waitForFunction(
      () =>
        document.querySelector("[data-watchlist-delete-copy-status]").textContent ===
        "Could not copy the watchlist name. Please select and copy it manually.",
    );
  });
});

test("cancel returns focus to the opener and a pending request blocks close", async () => {
  await withPage(deleteFormRoute, async (page) => {
    await page.evaluate(() => document.querySelector("[data-watchlist-delete-open]").focus());
    await openDialog(page);
    assert.equal(
      await page.evaluate(() => {
        const form = document.getElementById("watchlist-delete-form");
        form.classList.add("htmx-request");
        const event = new Event("cancel", { cancelable: true });
        document.getElementById("watchlist-delete-dialog").dispatchEvent(event);
        form.classList.remove("htmx-request");
        return event.defaultPrevented;
      }),
      true,
    );
    assert.equal(
      await page.evaluate(() => document.getElementById("watchlist-delete-dialog").open),
      true,
    );

    await page.evaluate(() => document.querySelector("[data-watchlist-delete-cancel]").click());
    assert.equal(
      await page.evaluate(() => document.getElementById("watchlist-delete-dialog").open),
      false,
    );
    assert.equal(
      await page.evaluate(() => document.activeElement.matches("[data-watchlist-actions-trigger]")),
      true,
    );
  });
});

test("the footer is busy while the request runs and shows the server error inline", async () => {
  await withPage(
    {
      ...deleteFormRoute,
      "POST /watchlists/41/delete": (_req, res) =>
        res
          .writeHead(500, { "x-janus-message": "Failed to delete watchlist. Please try again." })
          .end("Failed to delete watchlist. Please try again."),
    },
    async (page) => {
      await openDialog(page);
      const result = await page.evaluate(async (name) => {
        const form = document.getElementById("watchlist-delete-form");
        const input = document.getElementById("watchlist-delete-confirm");
        input.value = name;
        input.dispatchEvent(new Event("input", { bubbles: true }));
        const started = new Promise((resolve) => {
          document.addEventListener(
            "htmx:beforeRequest",
            () =>
              resolve(
                form.querySelector("[data-watchlist-delete-footer]").getAttribute("aria-busy"),
              ),
            { once: true },
          );
        });
        const failed = new Promise((resolve) => {
          document.addEventListener("htmx:responseError", resolve, { once: true });
        });
        form.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
        const busy = await started;
        const controls = [...form.querySelectorAll("input, button, select, textarea")];
        const allDisabled = controls.every((control) => control.disabled);
        await failed;
        return {
          busy,
          count: controls.length,
          allDisabled,
          open: document.getElementById("watchlist-delete-dialog").open,
          footerBusy: form
            .querySelector("[data-watchlist-delete-footer]")
            .hasAttribute("aria-busy"),
          error: document.querySelector("[data-watchlist-delete-error]").textContent,
          requestErrorHidden: document.getElementById("request-error").hidden,
          busyLabel: form.querySelector(".submit-label-busy").textContent,
        };
      }, NAME);
      assert.deepEqual(result, {
        busy: "true",
        count: 5,
        allDisabled: true,
        open: true,
        footerBusy: false,
        error: "Failed to delete watchlist. Please try again.",
        requestErrorHidden: true,
        busyLabel: "Deleting…",
      });
    },
  );
});
