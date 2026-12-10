import { describe, expect, it } from "vitest";
import { checkLazyTriggerOnce } from "./check-v2-frontend.mjs";

describe("V2 lazy HTMX trigger retryability", () => {
  it("rejects hx-trigger once on lazy hx-get loaders from PR #480 and PR #485", () => {
    const cardMenu = `
      <button
        type="button"
        hx-get="/watchlists/1/menu"
        hx-trigger="click once"
        hx-target="#card-menu-1"
      ></button>
    `;
    const section = `
      <details
        hx-get="/watchlists/sections/paused"
        hx-trigger="toggle[this.open] once"
        hx-target="#watchlist-section-body-paused"
      ></details>
    `;
    const cardViolations = checkLazyTriggerOnce("watchlist-card.html", cardMenu);
    const sectionViolations = checkLazyTriggerOnce("watchlist-browse.html", section);
    expect(cardViolations).toHaveLength(1);
    expect(cardViolations[0]).toContain("transient failure");
    expect(cardViolations[0]).toContain("DOM-state filter");
    expect(sectionViolations).toHaveLength(1);
    expect(sectionViolations[0]).toContain(
      "toggle[this.open && !!this.querySelector('.section-loading')]",
    );
  });

  it("accepts DOM-state filters that retry until the swap succeeds", () => {
    const valid = `
      <button
        type="button"
        hx-get="/watchlists/1/menu"
        hx-trigger="click[!document.getElementById('card-menu-1')?.childElementCount]"
        hx-target="#card-menu-1"
      ></button>
      <details
        hx-get="/watchlists/sections/paused"
        hx-trigger="toggle[this.open && !!this.querySelector('.section-loading')]"
        hx-target="#watchlist-section-body-paused"
      ></details>
    `;
    expect(checkLazyTriggerOnce("watchlist-card.html", valid)).toEqual([]);
  });
});
