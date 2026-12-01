import type { McpServer } from "@modelcontextprotocol/sdk/server/mcp.js";
import { z } from "zod";
import { entryValidationMessage } from "./BatchResult.server";
import { baseBatchResultSchema } from "./McpSchemas.server";
import { registerBatchTool } from "./RegisterBatchTool.server";
import { moveParentToWatchlistMutation } from "@/features/watchlists/move/MoveWatchlistItems.server";
import {
  anchorReferenceRefinement,
  moveInsertionPositionSchema,
} from "@/features/watchlists/move/Schema";
const moveParentResultSchema = baseBatchResultSchema.extend({
  watchlistId: z.number().optional(),
  parentId: z.string().optional(),
  destinationWatchlistId: z.number().optional(),
  affectedCount: z.number().optional(),
});

const moveParentInputSchema = z.object({
  watchlistId: z.number().int().optional(),
  parentId: z.string().optional(),
  destinationWatchlistId: z.number().int().optional(),
  position: moveInsertionPositionSchema.optional(),
  referenceItemId: z.number().int().positive().optional(),
});

const moveParentCommandSchema = z
  .object({
    watchlistId: z.number().int(),
    parentId: z.string(),
    destinationWatchlistId: z.number().int(),
    position: moveInsertionPositionSchema.optional(),
    referenceItemId: z.number().int().positive().optional(),
  })
  .superRefine(anchorReferenceRefinement);

const moveParentRequiredMessage = "watchlistId, parentId, and destinationWatchlistId are required.";

export function registerMoveWatchlistParentsTool(server: McpServer) {
  registerBatchTool(server, {
    name: "move_watchlist_parents",
    title: "Move whole watchlist parent groups",
    description:
      "Move every watchlist item belonging to one or more parents, such as all episodes of a TV series, from an explicit watchlist to an explicit destination watchlist as one requested operation. Each move targets a source watchlist and parent identity, moves the parent and its children together, and is processed independently, returning an ordered result that reports the parent and the number of items moved. Janus preserves its duplicate-prevention and destination-ordering rules: a custom-ordered destination requires an explicit position (beginning, end, before, or after), and a duplicate target is rejected without changing the source. This is a bulk operation and is distinct from move_watchlist_items, which moves a single item at a time.",
    entriesKey: "moves",
    entrySchema: moveParentInputSchema,
    resultSchema: moveParentResultSchema,
    annotations: { readOnlyHint: false, destructiveHint: true, idempotentHint: false },
    operation: moveParentResult,
  });
}

async function moveParentResult(input: z.infer<typeof moveParentInputSchema>, index: number) {
  const parsed = moveParentCommandSchema.safeParse(input);
  if (!parsed.success) return invalidMoveParentResult(input, index, parsed.error);

  const result = await moveParentToWatchlistMutation({
    watchlistId: parsed.data.watchlistId,
    parentId: parsed.data.parentId,
    destinationWatchlistId: parsed.data.destinationWatchlistId,
    position: parsed.data.position,
    referenceItemId: parsed.data.referenceItemId,
  });

  if (!result.success) {
    return moveParentFailureResult(input, index, result.code, result.message);
  }

  return {
    index,
    success: true,
    code: "moved",
    message: result.message,
    watchlistId: input.watchlistId,
    parentId: input.parentId,
    destinationWatchlistId: input.destinationWatchlistId,
    affectedCount: result.movedCount,
  };
}

function invalidMoveParentResult(
  input: z.infer<typeof moveParentInputSchema>,
  index: number,
  error: z.ZodError,
) {
  return {
    index,
    success: false,
    code: "validation_error",
    message: entryValidationMessage(error, moveParentRequiredMessage),
    watchlistId: input.watchlistId,
    parentId: input.parentId,
    destinationWatchlistId: input.destinationWatchlistId,
    affectedCount: 0,
  };
}

function moveParentFailureResult(
  input: z.infer<typeof moveParentInputSchema>,
  index: number,
  code: string,
  message: string,
) {
  return {
    index,
    success: false,
    code,
    message,
    watchlistId: input.watchlistId,
    parentId: input.parentId,
    destinationWatchlistId: input.destinationWatchlistId,
    affectedCount: 0,
  };
}
