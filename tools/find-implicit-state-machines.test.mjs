import { describe, expect, it } from "vitest";
import { findImplicitStateMachines } from "./find-implicit-state-machines.mjs";

describe("implicit state machine finder", () => {
  it("flags merge destination bools", () => {
    const findings = findImplicitStateMachines(
      "src/features/watchlists/merge_web/present.rs",
      "mode_new: bool,\nmode_existing: bool,\n",
    );
    expect(findings.map((finding) => finding.id)).toContain("paired-merge-mode-bools");
  });

  it("accepts a named merge destination mode", () => {
    const findings = findImplicitStateMachines(
      "src/features/watchlists/merge_web/present.rs",
      "destination: MergeDestinationMode,\n",
    );
    expect(findings).toEqual([]);
  });

  it("flags browse is_search bool", () => {
    const findings = findImplicitStateMachines(
      "src/features/watchlists/browse/mod.rs",
      "struct BrowseView {\n    is_search: bool,\n}\n",
    );
    expect(findings.map((finding) => finding.id)).toContain("browse-is-search-bool");
  });
});
