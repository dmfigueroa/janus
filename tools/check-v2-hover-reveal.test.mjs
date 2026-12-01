import { describe, expect, it } from "vitest";
import { checkHoverRevealSource } from "./check-v2-hover-reveal.mjs";

describe("V2 hover-reveal guardrails", () => {
  it("rejects the PR #443 card-rotation hover hide that diverged from v1", () => {
    const pastMistake = `
@media (hover: hover) and (pointer: fine) {
  button.card-menu-trigger,
  .card-rotation {
    opacity: 0;
  }

  .watchlist-card:hover button.card-menu-trigger,
  .watchlist-card:hover .card-rotation,
  button.card-menu-trigger:focus-visible,
  .card-rotation:focus-within {
    opacity: 1;
  }
}
`;
    const violations = checkHoverRevealSource("v2/static/app.css", pastMistake);
    expect(violations.length).toBe(1);
    expect(violations[0]).toContain("`.card-rotation`");
    expect(violations[0]).toContain("button.card-menu-trigger");
  });

  it("allows the v1-matching menu-trigger hover hide", () => {
    const allowed = `
@media (hover: hover) and (pointer: fine) {
  button.card-menu-trigger {
    opacity: 0;
  }

  .watchlist-card:hover button.card-menu-trigger,
  button.card-menu-trigger:focus-visible {
    opacity: 1;
  }
}
`;
    expect(checkHoverRevealSource("v2/static/app.css", allowed)).toEqual([]);
  });

  it("ignores opacity changes that are not opacity:0 hides", () => {
    const hoverTint = `
@media (hover: hover) and (pointer: fine) {
  .nav-item:hover {
    opacity: 0.9;
  }
}
`;
    expect(checkHoverRevealSource("v2/static/app.css", hoverTint)).toEqual([]);
  });
});
