import { describe, expect, it } from "vitest";
import { schemasMatch } from "./check-v1-schema.mjs";

describe("v1 schema freshness", () => {
  const committed = {
    watchlists: {
      columns: [{ name: "id", type: "INTEGER", notnull: 1 }],
    },
  };

  it("accepts a captured schema equal to the committed contract", () => {
    expect(schemasMatch(structuredClone(committed), committed)).toBe(true);
  });

  it("accepts the same contract when object keys are ordered differently", () => {
    const captured = {
      watchlists: {
        columns: [{ notnull: 1, type: "INTEGER", name: "id" }],
      },
    };
    expect(schemasMatch(captured, committed)).toBe(true);
  });

  it("rejects a captured schema whose column type diverges", () => {
    const captured = {
      watchlists: {
        columns: [{ name: "id", type: "TEXT", notnull: 1 }],
      },
    };
    expect(schemasMatch(captured, committed)).toBe(false);
  });
});
