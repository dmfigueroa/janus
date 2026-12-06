import { describe, expect, it } from "vitest";
import { checkContainedSwapSync } from "./check-v2-contained-sync.mjs";

const reference = 'hx-sync="#lineup-reorder:queue all"';

describe("contained swap sync", () => {
  it("rejects rotations-list.html before 75fed09", () => {
    const pastList = `
      <ul id="lineups-list">
        <li>
          <input
            hx-post="/v2/rotations/enable"
            hx-trigger="enable-change"
            hx-target="#lineups-list"
            hx-swap="outerHTML"
            data-lineup-enable
          />
          <button hx-get="/v2/rotations/custom/6/edit" hx-target="#lineup-editor-form" hx-swap="outerHTML">
            Edit
          </button>
        </li>
      </ul>`;
    const violations = checkContainedSwapSync(new Map([["rotations-list.html", pastList]]));
    expect(violations).toHaveLength(1);
    expect(violations[0]).toContain("v2/templates/rotations-list.html");
    expect(violations[0]).toContain("#lineups-list");
    expect(violations[0]).toContain(reference);
  });

  it("accepts the stable #lineup-reorder host", () => {
    const fixed = `
      <lineup-reorder id="lineup-reorder">
        <form
          hx-post="/rotations/enable"
          hx-target="#lineup-reorder"
          hx-swap="innerHTML"
          hx-sync="#lineup-reorder:queue all"
        ></form>
      </lineup-reorder>`;
    expect(checkContainedSwapSync(new Map([["rotations.html", fixed]]))).toEqual([]);
  });
});

describe("narrow containment", () => {
  it("rejects a card action whose dynamic target contains the form", () => {
    const templates = new Map([
      [
        "watchlists.html",
        `<watchlist-browser id="list-requests">{% include "watchlist-browse.html" %}</watchlist-browser>`,
      ],
      [
        "watchlist-browse.html",
        `<div id="watchlist-browse">{% include "watchlist-card.html" %}</div>`,
      ],
      [
        "watchlist-card.html",
        `<form hx-post="/watchlists/1/rotate" hx-target="{{card.target}}" hx-swap="outerHTML"></form>`,
      ],
    ]);
    const violations = checkContainedSwapSync(templates, ["#watchlist-browse", "#watch-now"]);
    expect(violations).toHaveLength(1);
    expect(violations[0]).toContain("{{card.target}}");
    expect(violations[0]).toContain("rotations-list.html");
  });

  it("ignores requests whose swap target cannot contain them", () => {
    const templates = new Map([
      [
        "notification-oob.html",
        `<div id="notification"><form hx-post="/watchlists/1/undo" hx-target="{{undo.target}}" hx-swap="outerHTML"></form></div>`,
      ],
      [
        "item-edit.html",
        `<button hx-get="/edit" hx-target="#item-edit-form" hx-swap="outerHTML">Edit</button>`,
      ],
      [
        "item-remove-form.html",
        `<form id="item-remove-form" hx-post="/remove" hx-target="#item-remove-form" hx-swap="outerHTML"></form>`,
      ],
    ]);
    expect(checkContainedSwapSync(templates, ["#watchlist-browse"])).toEqual([]);
  });
});
