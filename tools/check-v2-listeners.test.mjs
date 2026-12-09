import { describe, expect, it } from "vitest";
import { checkScriptSource } from "./check-v2-frontend.mjs";

describe("V2 pagehide listener teardown", () => {
  it("rejects unconditional pagehide abort teardown from PR #484 and earlier dialog modules", () => {
    const pastMistake = `
      const events = new AbortController();
      document.addEventListener("click", onClick, { signal: events.signal });
      window.addEventListener("pagehide", () => events.abort(), { once: true });
    `;
    const violations = checkScriptSource("static/watch-now-prototype.js", pastMistake);
    expect(violations).toHaveLength(1);
    expect(violations[0]).toContain("@janus/page-events");
    expect(violations[0]).toContain("createPageController()");
  });

  it("allows the shared page-events helper and non-aborting pagehide timers", () => {
    const sharedHelper = `
      window.addEventListener("pagehide", (event) => {
        if (event.persisted) return;
        controller.abort();
      }, { signal });
    `;
    expect(checkScriptSource("static/page-events.js", sharedHelper)).toEqual([]);

    const timerReset = `window.addEventListener("pagehide", clearCopyReset, { signal });`;
    expect(checkScriptSource("static/watchlist-delete-dialog.js", timerReset)).toEqual([]);
  });
});
