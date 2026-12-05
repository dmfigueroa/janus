import { describe, expect, it } from "vitest";
import {
  checkLayoutHtmxConfig,
  checkRefreshOobCoverage,
  checkScriptSource,
} from "./check-v2-frontend.mjs";

describe("V2 frontend guardrails", () => {
  it("rejects the former Safari closedBy pointer fallback from PR #318 and PR #372", () => {
    const pastMistake = `
      onPointerDown = (event) => {
        if (!("closedBy" in HTMLDialogElement.prototype)) {
          this.pressedOutside = pointerOutsideDialog(this.dialog, event);
        }
      };
    `;
    const violations = checkScriptSource("static/item-edit-dialog.js", pastMistake);
    expect(violations).toHaveLength(1);
    expect(violations[0]).toContain('closedby="any"');
  });

  it("rejects non-HTMX HTTP calls in V2 browser scripts", () => {
    expect(checkScriptSource("static/sample.js", 'fetch("/watchlists")')).toHaveLength(1);
    expect(checkScriptSource("static/sample.js", 'htmx.ajax("GET", "/watchlists")')).toHaveLength(
      1,
    );
    expect(checkScriptSource("static/sample.js", "new XMLHttpRequest()")).toHaveLength(1);
  });

  it("rejects the tuple-loop event listener registration from PR #372", () => {
    const pastMistake = `
      this.documentEvents.forEach(([type, listener]) => document.addEventListener(type, listener));
    `;
    const violations = checkScriptSource("static/item-edit-dialog.js", pastMistake);
    expect(violations).toHaveLength(1);
    expect(violations[0]).toContain("addEventListener");
  });

  it("accepts explicit string-literal event listeners and native dialog calls", () => {
    const validScript = `
      document.addEventListener("click", this.onClick);
      document.removeEventListener("click", this.onClick);
      source.addEventListener(
        "htmx:afterRequest",
        this.onAfterRequest,
      );
      this.dialog.showModal();
    `;
    expect(checkScriptSource("static/item-edit-dialog.js", validScript)).toEqual([]);
  });

  it("rejects layout.html missing disableInheritance (PR #372 P1 root cause)", () => {
    const pastLayout = `<!doctype html><html><head><meta charset="utf-8" /></head></html>`;
    expect(checkLayoutHtmxConfig(pastLayout)).toHaveLength(1);

    const fixedLayout = `<!doctype html><html><head><meta name="htmx-config" content='{"disableInheritance":true}' /></head></html>`;
    expect(checkLayoutHtmxConfig(fixedLayout)).toEqual([]);
  });

  it("rejects unrefreshed sibling dialog forms from PR #318 and PR #370", () => {
    const templates = new Map([
      [
        "watchlist.html",
        `<main class="watchlist"></main>
         <span id="watchlist-refresh" hidden hx-get="" hx-target=".watchlist" hx-select=".watchlist" hx-select-oob="#watchlist-form"></span>
         {% include "watchlist-dialog.html" %}
         {% include "custom-item-dialog.html" %}
         {% include "item-edit-dialog.html" %}`,
      ],
      [
        "watchlist-dialog.html",
        `<dialog id="watchlist-dialog"><form id="watchlist-form"><input name="name" /></form></dialog>`,
      ],
      [
        "custom-item-dialog.html",
        `<dialog id="custom-item-dialog"><form id="custom-item-form"><input name="title" /></form></dialog>`,
      ],
      [
        "item-edit-dialog.html",
        `<dialog id="item-edit-dialog"><form id="item-edit-form" class="dialog-form"></form></dialog>`,
      ],
    ]);

    const violations = checkRefreshOobCoverage("watchlist.html", templates);
    expect(violations).toHaveLength(1);
    expect(violations[0]).toContain("#custom-item-form");
    expect(violations[0]).toContain("hx-select-oob");
  });
});

describe("processed HTMX attribute mutations", () => {
  it("rejects mutating processed HTMX verbs from the merge dialog in PR #453", () => {
    const pastMistake = `
      form.method = "get";
      form.setAttribute("action", "/watchlists/merge");
      form.setAttribute("hx-get", "/watchlists/merge");
      form.removeAttribute("hx-post");
      form.requestSubmit();
    `;
    const violations = checkScriptSource("static/watchlist-merge.js", pastMistake);
    expect(violations).toHaveLength(1);
    expect(violations[0]).toContain("dedicated element");
    expect(violations[0]).toContain("request time");
  });

  it("rejects setAttribute and removeAttribute for every captured hx-* name", () => {
    for (const name of [
      "hx-get",
      "hx-post",
      "hx-put",
      "hx-patch",
      "hx-delete",
      "hx-trigger",
      "hx-target",
      "hx-swap",
    ]) {
      expect(
        checkScriptSource("static/sample.js", `el.setAttribute("${name}", "/x")`),
      ).toHaveLength(1);
      expect(checkScriptSource("static/sample.js", `el.removeAttribute('${name}')`)).toHaveLength(
        1,
      );
    }
    const multiline = `el.setAttribute(\n  "hx-target",\n  "#watchlist-merge-form",\n);`;
    expect(checkScriptSource("static/sample.js", multiline)).toHaveLength(1);
  });

  it("accepts hx-vals updates that HTMX reads at request time", () => {
    const script = `
      if (values) source.setAttribute("hx-vals", JSON.stringify(values));
      if (values) source.removeAttribute("hx-vals");
    `;
    expect(checkScriptSource("static/watchlist-reorder.js", script)).toEqual([]);
  });
});
