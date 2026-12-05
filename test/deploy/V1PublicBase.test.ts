import { describe, expect, it } from "vitest";
import { parseV1PublicBase } from "../../tools/V1PublicBase";

describe("parseV1PublicBase", () => {
  it("maps an unset value to the root mount", () => {
    expect(parseV1PublicBase(undefined)).toEqual({
      viteBase: "/",
      routerBasepath: "/",
    });
  });

  it("maps / to the root mount", () => {
    expect(parseV1PublicBase("/")).toEqual({
      viteBase: "/",
      routerBasepath: "/",
    });
  });

  it("maps /v1 to the prefixed mount", () => {
    expect(parseV1PublicBase("/v1")).toEqual({
      viteBase: "/v1/",
      routerBasepath: "/v1",
    });
  });

  it("rejects an empty string", () => {
    expect(() => parseV1PublicBase("")).toThrow(
      'JANUS_V1_PUBLIC_BASE must be unset, "/", or "/v1" (received "")',
    );
  });

  it("rejects a trailing slash on /v1", () => {
    expect(() => parseV1PublicBase("/v1/")).toThrow(
      'JANUS_V1_PUBLIC_BASE must be unset, "/", or "/v1" (received "/v1/")',
    );
  });

  it("rejects any other path", () => {
    expect(() => parseV1PublicBase("/v2")).toThrow(
      'JANUS_V1_PUBLIC_BASE must be unset, "/", or "/v1" (received "/v2")',
    );
  });
});
