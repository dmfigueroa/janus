import { describe, expect, it } from "vitest";
import { installMcpHarness } from "@test/support/McpHarness";

const lineupToolNames = [
  "list_lineups",
  "get_lineup",
  "create_lineups",
  "update_lineups",
  "set_lineup_watchlists",
  "delete_lineups",
  "reorder_lineups",
];

type ListedTool = {
  name: string;
  title?: string;
  description?: string;
  inputSchema?: unknown;
  outputSchema?: unknown;
};

describe("MCP tool schema contract", () => {
  const mcp = installMcpHarness();

  it("advertises title, description, and outputSchema for every tool", async () => {
    const tools = (await mcp.client.listTools()).tools as ListedTool[];
    expect(tools.map((tool) => tool.name)).toEqual(expect.arrayContaining(lineupToolNames));
    expect(tools.flatMap(schemaGaps)).toEqual([]);
  });

  it("returns lineup and watchlist reads that satisfy their output schemas", async () => {
    const { watchlistItems } = await import("@/db/Schema");
    await mcp.database.getDb().insert(watchlistItems).values({
      watchlistId: 1,
      tmdbId: "schema-item",
      source: "tmdb",
      mediaType: "movie",
      title: "Schema Item",
    });
    const listed = await mcp.client.callTool({ name: "list_lineups", arguments: {} });
    expect(listed.isError).not.toBe(true);
    const lineups = readLineups(listed.structuredContent);
    expect(lineups.length).toBeGreaterThan(0);
    const detail = await mcp.client.callTool({
      name: "get_lineup",
      arguments: { reference: lineups[0]?.reference },
    });
    expect(detail.isError).not.toBe(true);
    const summaries = await mcp.client.callTool({ name: "list_watchlists", arguments: {} });
    expect(summaries.isError).not.toBe(true);
    expect(JSON.stringify(summaries.structuredContent)).toContain("Schema Item");
  });
});

function schemaGaps(tool: ListedTool) {
  const gaps: string[] = [];
  if (typeof tool.title !== "string" || tool.title.length === 0) gaps.push(`${tool.name} title`);
  if (typeof tool.description !== "string" || tool.description.length === 0) {
    gaps.push(`${tool.name} description`);
  }
  if (!tool.outputSchema || typeof tool.outputSchema !== "object") {
    gaps.push(`${tool.name} outputSchema`);
  }
  if (hasSingleBranchItemAnyOf(tool.inputSchema))
    gaps.push(`${tool.name} single-branch item anyOf`);
  return gaps;
}

function readLineups(content: unknown) {
  if (!content || typeof content !== "object" || !("lineups" in content)) {
    throw new Error("list_lineups returned no lineups");
  }
  const lineups = content.lineups;
  if (!Array.isArray(lineups)) throw new Error("list_lineups returned no lineups");
  return lineups as Array<{ reference?: unknown }>;
}

function hasSingleBranchItemAnyOf(schema: unknown): boolean {
  if (Array.isArray(schema)) return schema.some(hasSingleBranchItemAnyOf);
  if (!schema || typeof schema !== "object") return false;
  const record = schema as Record<string, unknown>;
  if (isSingleBranchAnyOf(record.items)) return true;
  return Object.values(record).some(hasSingleBranchItemAnyOf);
}

function isSingleBranchAnyOf(schema: unknown) {
  if (!schema || typeof schema !== "object" || Array.isArray(schema)) return false;
  const anyOf = (schema as { anyOf?: unknown }).anyOf;
  return Array.isArray(anyOf) && anyOf.length === 1;
}
