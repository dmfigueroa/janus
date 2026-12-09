const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { boot, listHtml } = require("./lineups-harness.cjs");

const root = path.resolve(__dirname, "..");

test("arrow reorder announces moved position, reconciles on failure, and enable rollback shows row error", async () => {
  const initial = [
    { key: "system-movie", ref: "system:movie", name: "Movies", custom: false },
    { key: "custom-6", ref: "custom:6", name: "Friends", custom: true },
  ];
  const session = await boot(initial);
  try {
    const swapped = listHtml([initial[1], initial[0]]);
    await session.page.evaluate((swapped) => {
      window.__requests = [];
      const reorder = document.getElementById("lineup-reorder");
      const recovery = document.getElementById("lineups-recovery");
      reorder.addEventListener("reorder", () => {
        const references = JSON.parse(reorder.getAttribute("hx-vals")).references;
        window.__requests.push(references);
        const succeed = window.__requests.length === 1;
        if (succeed) {
          reorder.innerHTML = swapped;
          document.dispatchEvent(
            new CustomEvent("htmx:afterSwap", { bubbles: true, detail: { target: reorder } }),
          );
        }
        reorder.dispatchEvent(
          new CustomEvent("htmx:afterRequest", {
            bubbles: true,
            detail: {
              elt: reorder,
              successful: succeed,
              xhr: { getResponseHeader: () => (succeed ? null : "Reorder failed.") },
            },
          }),
        );
      });
      recovery.addEventListener("reconcile", () => {
        reorder.innerHTML = swapped;
        recovery.dispatchEvent(
          new CustomEvent("htmx:afterRequest", {
            bubbles: true,
            detail: { elt: recovery, successful: true },
          }),
        );
      });
    }, swapped);

    await session.page.evaluate(() =>
      document.querySelector('[aria-label="Move Friends up"]').click(),
    );
    await session.page.waitForFunction(
      () =>
        document.getElementById("lineup-reorder-status").textContent ===
        "Friends moved to position 1 of 2.",
    );
    assert.deepEqual(await session.page.evaluate(() => window.__requests), [
      "custom:6,system:movie",
    ]);

    await session.page.evaluate(() =>
      document.querySelector('[aria-label="Move Friends down"]').click(),
    );
    await session.page.waitForFunction(
      () => document.getElementById("lineup-reorder-error").textContent === "Reorder failed.",
    );
    assert.equal(
      await session.page.evaluate(() => document.getElementById("lineup-reorder-error").hidden),
      false,
    );
    assert.equal(
      await session.page.evaluate(
        () => document.querySelector("li[data-lineup-key]").dataset.lineupKey,
      ),
      "custom-6",
    );

    await session.page.evaluate(() => {
      const enableForm = document.querySelector("[data-lineup-enable-form]");
      const toggle = enableForm.querySelector("[data-lineup-enable]");
      toggle.checked = false;
      toggle.dispatchEvent(new Event("change", { bubbles: true }));
      document.dispatchEvent(
        new CustomEvent("htmx:afterRequest", {
          bubbles: true,
          detail: {
            elt: enableForm,
            successful: false,
            xhr: { getResponseHeader: () => "Toggle failed." },
          },
        }),
      );
    });
    assert.equal(
      await session.page.evaluate(() => document.querySelector("[data-lineup-enable]").checked),
      true,
    );
    assert.equal(
      await session.page.evaluate(
        () => document.querySelector("[data-lineup-row-error]").textContent,
      ),
      "Toggle failed.",
    );
  } finally {
    await session.close();
  }
});

test("manage templates coordinate all list-replacing HTMX requests on stable #lineup-reorder host", () => {
  const page = fs.readFileSync(path.join(root, "templates/rotations.html"), "utf8");
  const list = fs.readFileSync(path.join(root, "templates/rotations-list.html"), "utf8");
  for (const snippet of [
    'hx-target="#lineup-reorder"',
    'hx-swap="innerHTML"',
    'hx-sync="#lineup-reorder:queue all"',
    'hx-disabled-elt="#lineup-reorder input, #lineup-reorder button"',
  ]) {
    assert.ok(page.includes(snippet), `rotations.html missing ${snippet}`);
    assert.ok(list.includes(snippet), `rotations-list.html missing ${snippet}`);
  }
  assert.ok(!page.includes('hx-target="#lineups-list"'), "rotations.html must target stable host");
  assert.ok(
    !list.includes('hx-target="#lineups-list"'),
    "rotations-list.html must target stable host",
  );
});
