import { describe, expect, it } from "vitest";
import { checkLayoutHtmxConfig, checkScriptSource } from "./check-v2-frontend.mjs";
import { checkPageHideTeardown } from "./check-v2-listeners.mjs";

describe("V2 pagehide listener teardown", () => {
  it("rejects unconditional pagehide abort teardown from PR #484 and earlier dialog modules", () => {
    const pastMistake = `
      const events = new AbortController();
      document.addEventListener("click", onClick, { signal: events.signal });
      window.addEventListener("pagehide", () => events.abort(), { once: true });
    `;
    const violations = checkPageHideTeardown("static/watch-now-prototype.js", pastMistake);
    expect(violations).toHaveLength(1);
    expect(violations[0]).toContain("@janus/page-events");
    expect(violations[0]).toContain("createPageController()");

    const withSignal = `
      const events = new AbortController();
      window.addEventListener("pagehide", () => events.abort(), { signal: events.signal });
    `;
    expect(checkScriptSource("static/watch-now-prototype.js", withSignal)).toHaveLength(1);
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

describe("V2 AbortSignal listener enforcement", () => {
  it("rejects the PR #476 boolean capture listener and signal-less listeners from app.js", () => {
    const pastMistake = `
      document.addEventListener("error", handleBrokenImage, true);
      document.addEventListener("htmx:responseError", showResponseError);
      window.addEventListener("load", registerServiceWorker, { once: true });
    `;
    const violations = checkScriptSource("static/app.js", pastMistake);
    expect(violations).toHaveLength(3);
    expect(violations[0]).toContain('"error"');
    expect(violations[0]).toContain("{ signal }");
    expect(violations[0]).toContain("@janus/page-events");
    expect(violations[1]).toContain('"htmx:responseError"');
    expect(violations[2]).toContain('"load"');
  });

  it("accepts { signal } options with capture/passive/once and signal abort cleanup", () => {
    const valid = `
      document.addEventListener("error", handleBrokenImage, { capture: true, signal });
      window.addEventListener("scroll", onScroll, { passive: true, signal: controller.signal });
      window.addEventListener("load", registerServiceWorker, { once: true, signal });
      signal.addEventListener("abort", () => observer.disconnect(), { once: true });
    `;
    expect(checkScriptSource("static/app.js", valid)).toEqual([]);
  });
});

describe("V2 layout importmap ordering", () => {
  it("rejects <script type=module> before <script type=importmap> (WebKit module resolution failure)", () => {
    const broken = `
      <meta name="htmx-config" content='{"disableInheritance":true}' />
      <script type="module" src="/static/app.js"></script>
      <script type="importmap">{"imports":{"@janus/page-events":"/static/page-events.js"}}</script>
    `;
    const violations = checkLayoutHtmxConfig(broken);
    expect(violations).toHaveLength(1);
    expect(violations[0]).toContain("importmap");
    expect(violations[0]).toContain("WebKit");

    const fixed = `
      <meta name="htmx-config" content='{"disableInheritance":true}' />
      <script type="importmap">{"imports":{"@janus/page-events":"/static/page-events.js"}}</script>
      <script type="module" src="/static/app.js"></script>
    `;
    expect(checkLayoutHtmxConfig(fixed)).toEqual([]);
  });
});
