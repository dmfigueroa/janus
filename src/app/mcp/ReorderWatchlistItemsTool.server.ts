import type { McpServer } from "@modelcontextprotocol/sdk/server/mcp.js";
import { z } from "zod";
import { baseBatchResultSchema } from "./McpSchemas.server";
import { registerBatchTool } from "./RegisterBatchTool.server";
import {
  reorderItems,
  type ReorderFailureCode,
} from "@/features/watchlists/reorder/Mutation.server";
const reorderResultSchema = baseBatchResultSchema.extend({
  watchlistId: z.number().optional(),
  movedItemId: z.number().optional(),
  referenceItemId: z.number().optional(),
});

const reorderInputSchema = z.object({
  watchlistId: z.number().int().optional(),
  movedItemId: z.number().int().optional(),
  referenceItemId: z.number().int().optional(),
  position: z.enum(["before", "after"]).optional(),
});

const reorderCommandSchema = z.object({
  watchlistId: z.number().int(),
  movedItemId: z.number().int(),
  referenceItemId: z.number().int(),
  position: z.enum(["before", "after"]),
});

export function registerReorderWatchlistItemsTool(server: McpServer) {
  registerBatchTool(server, {
    name: "reorder_watchlist_items",
    title: "Reorder watchlist items",
    description:
      "Reorder one or more watchlist items within a custom-ordered watchlist, moving each item before or after a reference item. Each reorder targets an explicit watchlist, moved item ID, reference item ID, and before-or-after position, is processed independently, and returns an ordered result. Only custom-ordered watchlists accept reorders. This changes the order of items and is consequential, so confirm before applying.",
    entriesKey: "reorders",
    entrySchema: reorderInputSchema,
    resultSchema: reorderResultSchema,
    annotations: { readOnlyHint: false, destructiveHint: true, idempotentHint: false },
    operation: reorderResult,
  });
}

async function reorderResult(input: z.infer<typeof reorderInputSchema>, index: number) {
  const parsed = reorderCommandSchema.safeParse(input);
  if (!parsed.success) return invalidReorderResult(input, index);

  const result = await reorderItems(parsed.data);

  if (!result.success) {
    return reorderFailureResult(input, index, result.code, result.message);
  }

  return {
    index,
    success: true,
    code: "reordered",
    message: "Watchlist items reordered.",
    watchlistId: input.watchlistId,
    movedItemId: input.movedItemId,
    referenceItemId: input.referenceItemId,
  };
}

function invalidReorderResult(input: z.infer<typeof reorderInputSchema>, index: number) {
  return {
    index,
    success: false,
    code: "validation_error",
    message: "watchlistId, movedItemId, referenceItemId, and position are required.",
    watchlistId: input.watchlistId,
    movedItemId: input.movedItemId,
    referenceItemId: input.referenceItemId,
  };
}

function reorderFailureResult(
  input: z.infer<typeof reorderInputSchema>,
  index: number,
  code: ReorderFailureCode,
  message: string,
) {
  return {
    index,
    success: false,
    code,
    message,
    watchlistId: input.watchlistId,
    movedItemId: input.movedItemId,
    referenceItemId: input.referenceItemId,
  };
}
