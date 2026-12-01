import { readLineup, readLineups } from "@/features/lineups/read/LineupRead.server";
import type { McpServer } from "@modelcontextprotocol/sdk/server/mcp.js";
import { z } from "zod";
import { settleWrite } from "./ExecuteWriteBatch.server";
import { positiveIntIdSchema } from "./McpSchemas.server";
import { registerBatchTool } from "./RegisterBatchTool.server";
import {
  lineupBatchResultSchema,
  lineupCommandResultSchema,
  lineupSchema,
} from "./LineupOutput.server";
import {
  createLineup,
  deleteLineup,
  reorderLineups,
  setLineupWatchlists,
  updateLineup,
} from "@/features/lineups/manage/LineupConfiguration.server";
import { lineupReferenceSchema } from "@/features/lineups/LineupReference";
import { asMcpContent } from "./McpToolResponse.server";

const createInput = z.object({ name: z.string() });
const updateInput = z.object({
  reference: lineupReferenceSchema,
  name: z.string().optional(),
  enabled: z.boolean().optional(),
});
async function batchResult<T>(
  input: unknown,
  index: number,
  schema: z.ZodType<T>,
  operation: (value: T) => Promise<{ success: boolean; code?: string; message?: string }>,
  successCode: string,
) {
  const parsed = schema.safeParse(input);
  if (!parsed.success)
    return {
      index,
      success: false,
      code: "validation_error",
      message: "Invalid lineup input.",
    };
  const outcome = await operation(parsed.data);
  return formatBatchResult(index, outcome, successCode);
}
function formatBatchResult(
  index: number,
  outcome: { success: boolean; code?: string; message?: string },
  successCode: string,
) {
  const defaults = batchDefaults(outcome.success, successCode);
  return {
    index,
    ...outcome,
    code: outcome.code ?? defaults.code,
    message: outcome.message ?? defaults.message,
  };
}
function batchDefaults(success: boolean, successCode: string) {
  return success
    ? { code: successCode, message: "Lineup updated." }
    : { code: "validation_error", message: "Lineup change failed." };
}

const createLineupResult = (input: unknown, index: number) =>
  batchResult(input, index, createInput, ({ name }) => createLineup(name), "created");

const updateLineupResult = (input: unknown, index: number) =>
  batchResult(
    input,
    index,
    updateInput,
    (value) => updateLineup(value.reference, value),
    "updated",
  );

const deleteLineupResult = (entry: unknown, index: number) =>
  batchResult(entry, index, lineupReferenceSchema, deleteLineup, "deleted");

export function registerLineupTools(server: McpServer) {
  registerLineupReads(server);
  registerLineupBatches(server);
  registerLineupCommands(server);
}

function registerLineupReads(server: McpServer) {
  server.registerTool(
    "list_lineups",
    {
      title: "List lineups",
      description: "List all lineups in configured order.",
      outputSchema: { lineups: z.array(lineupSchema) },
      annotations: { readOnlyHint: true, destructiveHint: false },
    },
    async () => asMcpContent({ lineups: await readLineups() }),
  );
  server.registerTool(
    "get_lineup",
    {
      title: "Get lineup",
      description: "Read configured and eligible watchlists in a lineup.",
      inputSchema: { reference: lineupReferenceSchema },
      outputSchema: {
        success: z.boolean(),
        lineup: lineupSchema.optional(),
        code: z.string().optional(),
        message: z.string().optional(),
      },
      annotations: { readOnlyHint: true, destructiveHint: false },
    },
    async ({ reference: requested }) => {
      const lineup = await readLineup(requested);
      return asMcpContent(
        lineup
          ? { success: true, lineup }
          : { success: false, code: "not_found", message: "Lineup not found." },
      );
    },
  );
}

function registerLineupBatches(server: McpServer) {
  registerBatchTool(server, {
    name: "create_lineups",
    title: "Create lineups",
    description: "Create custom lineups in order.",
    entriesKey: "lineups",
    entrySchema: createInput,
    resultSchema: lineupBatchResultSchema,
    annotations: { readOnlyHint: false, destructiveHint: false },
    operation: createLineupResult,
  });
  registerBatchTool(server, {
    name: "update_lineups",
    title: "Update lineups",
    description: "Rename or enable lineups.",
    entriesKey: "lineups",
    entrySchema: updateInput,
    resultSchema: lineupBatchResultSchema,
    annotations: { readOnlyHint: false, destructiveHint: false },
    operation: updateLineupResult,
  });
  registerBatchTool(server, {
    name: "delete_lineups",
    title: "Delete lineups",
    description: "Delete custom lineups without deleting watchlists.",
    entriesKey: "lineups",
    entrySchema: lineupReferenceSchema,
    resultSchema: lineupBatchResultSchema,
    annotations: { readOnlyHint: false, destructiveHint: true },
    operation: deleteLineupResult,
  });
}

function registerLineupCommands(server: McpServer) {
  server.registerTool(
    "set_lineup_watchlists",
    {
      title: "Set lineup watchlists",
      description: "Replace all configured watchlists in a custom lineup.",
      inputSchema: {
        reference: lineupReferenceSchema,
        watchlistIds: z.array(positiveIntIdSchema),
      },
      outputSchema: lineupCommandResultSchema.shape,
      annotations: { readOnlyHint: false, destructiveHint: true, idempotentHint: true },
    },
    async ({ reference, watchlistIds }) => {
      const settled = await settleWrite("set_lineup_watchlists", () =>
        setLineupWatchlists(reference, watchlistIds),
      );
      return asMcpContent(settled.ok ? settled.value : settled.failure);
    },
  );
  server.registerTool(
    "reorder_lineups",
    {
      title: "Reorder lineups",
      description: "Replace the complete order of all lineups.",
      inputSchema: { lineups: z.array(lineupReferenceSchema) },
      outputSchema: lineupCommandResultSchema.shape,
      annotations: { readOnlyHint: false, destructiveHint: false, idempotentHint: true },
    },
    async ({ lineups }) => {
      const settled = await settleWrite("reorder_lineups", () => reorderLineups(lineups));
      return asMcpContent(settled.ok ? settled.value : settled.failure);
    },
  );
}
