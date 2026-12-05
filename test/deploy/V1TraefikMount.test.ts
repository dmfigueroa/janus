import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const composePath = resolve(dirname(fileURLToPath(import.meta.url)), "../../deploy/compose.yaml");

describe("production Traefik v1 mount", () => {
  it("forwards /v1 unchanged", () => {
    const compose = readFileSync(composePath, "utf8");

    const stripPrefixLines = compose
      .split("\n")
      .filter((line) => line.toLowerCase().includes("stripprefix"));

    expect(compose).toContain("PathPrefix(`/v1`)");
    expect(stripPrefixLines).toEqual([]);
    expect(compose).not.toContain("routers.janus-v1.middlewares");
    expect(compose).toContain("fetch('http://127.0.0.1:3000/v1/')");
  });
});
