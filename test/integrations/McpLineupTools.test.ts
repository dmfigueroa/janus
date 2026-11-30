import { describe, expect, it } from "vitest";
import { installMcpHarness } from "@test/support/McpHarness";

describe("MCP lineup tools", () => {
  const mcp = installMcpHarness();

  it("manages lineups through explicit MCP references and replacement operations", async () => {
    const tools = (await mcp.client.listTools()).tools;
    expect(tools.find((tool) => tool.name === "delete_lineups")?.annotations).toMatchObject({
      destructiveHint: true,
    });
    expect(tools.find((tool) => tool.name === "list_lineups")?.annotations).toMatchObject({
      readOnlyHint: true,
    });
    const created = await mcp.client.callTool({
      name: "create_lineups",
      arguments: { lineups: [{ name: "MCP context" }, { name: "movies" }] },
    });
    expect(created.structuredContent).toMatchObject({
      results: [
        { index: 0, success: true },
        { index: 1, success: false },
      ],
    });
    const list = await mcp.client.callTool({ name: "list_lineups", arguments: {} });
    const content = list.structuredContent as {
      lineups: Array<{ name: string; reference: { kind: "custom"; id: number } }>;
    };
    const reference = content.lineups.find((lineup) => lineup.name === "MCP context")!.reference;
    expect(reference).toMatchObject({ kind: "custom", id: expect.any(Number) });
    const replacement = await mcp.client.callTool({
      name: "set_lineup_watchlists",
      arguments: { reference, watchlistIds: [1, 2] },
    });
    expect(replacement.structuredContent).toMatchObject({ success: true });
    const rejected = await mcp.client.callTool({
      name: "set_lineup_watchlists",
      arguments: { reference, watchlistIds: [1, 1] },
    });
    expect(rejected.structuredContent).toMatchObject({
      success: false,
      code: "validation_error",
      message: "Watchlist IDs must be distinct and exist.",
    });
    const detail = await mcp.client.callTool({ name: "get_lineup", arguments: { reference } });
    expect(detail.structuredContent).toMatchObject({
      success: true,
      lineup: { configuredCount: 2, eligibleCount: 0 },
    });
    const forbidden = await mcp.client.callTool({
      name: "delete_lineups",
      arguments: { lineups: [{ kind: "system", key: "movie" }] },
    });
    expect(forbidden.structuredContent).toMatchObject({
      results: [{ index: 0, success: false, code: "forbidden" }],
    });
    const badOrder = await mcp.client.callTool({
      name: "reorder_lineups",
      arguments: { lineups: [reference] },
    });
    expect(badOrder.structuredContent).toMatchObject({ success: false, code: "validation_error" });
    const mixedUpdates = await mcp.client.callTool({
      name: "update_lineups",
      arguments: {
        lineups: [
          { reference },
          { reference, enabled: false },
          { reference: { kind: "custom", id: "bad" }, name: "Invalid" },
          { reference, name: "Movies" },
        ],
      },
    });
    expect(mixedUpdates.structuredContent).toMatchObject({
      results: [
        { index: 0, success: false, code: "validation_error" },
        { index: 1, success: true, code: "updated" },
        { index: 2, success: false, code: "validation_error" },
        {
          index: 3,
          success: false,
          code: "validation_error",
          message: "Movies is reserved for an automatic lineup.",
        },
      ],
    });
  });
});
