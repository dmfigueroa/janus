import type { McpServer } from "@modelcontextprotocol/sdk/server/mcp.js";
import { z } from "zod";
import { entryValidationMessage } from "./BatchResult.server";
import { baseBatchResultSchema } from "./McpSchemas.server";
import { registerBatchTool } from "./RegisterBatchTool.server";
import { moveItemToWatchlistMutation } from "@/features/watchlists/move/MoveWatchlistItems.server";
import {
  anchorReferenceRefinement,
  moveInsertionPositionSchema,
} from "@/features/watchlists/move/Schema";
const moveItemResultSchema = baseBatchResultSchema.extend({
  watchlistItemId: z.number().optional(),
  destinationWatchlistId: z.number().optional(),
  affectedCount: z.number().optional(),
});

const moveItemInputSchema = z.object({
  watchlistItemId: z.number().int().optional(),
  destinationWatchlistId: z.number().int().optional(),
  position: moveInsertionPositionSchema.optional(),
  referenceItemId: z.number().int().positive().optional(),
});

const moveItemCommandSchema = z
  .object({
    watchlistItemId: z.number().int(),
    destinationWatchlistId: z.number().int(),
    position: moveInsertionPositionSchema.optional(),
    referenceItemId: z.number().int().positive().optional(),
  })
  .superRefine(anchorReferenceRefinement);

const moveItemRequiredMessage = "watchlistItemId and destinationWatchlistId are required.";

export function registerMoveWatchlistItemsTool(server: McpServer) {
  registerBatchTool(server, {
    name: "move_watchlist_items",
    title: "Move watchlist items",
    description:
      "Move one or more individual watchlist items from their current watchlist to an explicit destination watchlist by their stable internal Janus watchlist item ID. Each move targets a single item, never moves sibling items or the whole parent group, and is processed independently, returning an ordered result. Janus preserves its duplicate-prevention and destination-ordering rules: a custom-ordered destination requires an explicit position (beginning, end, before, or after), and a duplicate target is rejected without changing the source. To move every item of a series or other parent together, use move_watchlist_parents instead.",
    entriesKey: "moves",
    entrySchema: moveItemInputSchema,
    resultSchema: moveItemResultSchema,
    annotations: { readOnlyHint: false, destructiveHint: false, idempotentHint: false },
    operation: moveItemResult,
  });
}

async function moveItemResult(input: z.infer<typeof moveItemInputSchema>, index: number) {
  const parsed = moveItemCommandSchema.safeParse(input);
  if (!parsed.success) return invalidMoveItemResult(input, index, parsed.error);

  const result = await moveItemToWatchlistMutation({
    itemId: parsed.data.watchlistItemId,
    destinationWatchlistId: parsed.data.destinationWatchlistId,
    position: parsed.data.position,
    referenceItemId: parsed.data.referenceItemId,
  });

  if (!result.success) {
    return moveItemFailureResult(input, index, result.code, result.message);
  }

  return {
    index,
    success: true,
    code: "moved",
    message: result.message,
    watchlistItemId: input.watchlistItemId,
    destinationWatchlistId: input.destinationWatchlistId,
    affectedCount: result.movedCount,
  };
}

function invalidMoveItemResult(
  input: z.infer<typeof moveItemInputSchema>,
  index: number,
  error: z.ZodError,
) {
  return {
    index,
    success: false,
    code: "validation_error",
    message: entryValidationMessage(error, moveItemRequiredMessage),
    watchlistItemId: input.watchlistItemId,
    destinationWatchlistId: input.destinationWatchlistId,
    affectedCount: 0,
  };
}

function moveItemFailureResult(
  input: z.infer<typeof moveItemInputSchema>,
  index: number,
  code: string,
  message: string,
) {
  return {
    index,
    success: false,
    code,
    message,
    watchlistItemId: input.watchlistItemId,
    destinationWatchlistId: input.destinationWatchlistId,
    affectedCount: 0,
  };
}
