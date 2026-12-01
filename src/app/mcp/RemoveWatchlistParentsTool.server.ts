import type { McpServer } from "@modelcontextprotocol/sdk/server/mcp.js";
import { z } from "zod";
import { removeWatchlistParentMutation } from "@/features/watchlists/remove/RemoveFromWatchlist.server";
import { baseBatchResultSchema } from "./McpSchemas.server";
import { registerBatchTool } from "./RegisterBatchTool.server";

const parentRemovalResultSchema = baseBatchResultSchema.extend({
  watchlistId: z.number().optional(),
  parentId: z.string().optional(),
  affectedCount: z.number().optional(),
});

const parentRemovalInputSchema = z.object({
  watchlistId: z.number().int().optional(),
  parentId: z.string().optional(),
});

const parentRemovalCommandSchema = z.object({
  watchlistId: z.number().int(),
  parentId: z.string(),
});

export function registerRemoveWatchlistParentsTool(server: McpServer) {
  registerBatchTool(server, {
    name: "remove_watchlist_parents",
    title: "Remove whole watchlist parent groups",
    description:
      "Remove every watchlist item belonging to one or more parents, such as all episodes of a TV series, from an explicit watchlist. Each removal targets a watchlist and parent identity and is processed independently, returning an ordered result that reports the parent and the number of items removed. This is irreversible and removes all items of the selected parent; it is distinct from remove_watchlist_items, which removes a single item at a time.",
    entriesKey: "removals",
    entrySchema: parentRemovalInputSchema,
    resultSchema: parentRemovalResultSchema,
    annotations: { readOnlyHint: false, destructiveHint: true, idempotentHint: false },
    operation: removeWatchlistParentResult,
  });
}

async function removeWatchlistParentResult(
  input: z.infer<typeof parentRemovalInputSchema>,
  index: number,
) {
  const parsed = parentRemovalCommandSchema.safeParse(input);
  if (!parsed.success) return invalidParentRemovalResult(input, index);

  const result = await removeWatchlistParentMutation({
    watchlistId: parsed.data.watchlistId,
    parentId: parsed.data.parentId,
  });

  return {
    index,
    success: true,
    code: "removed",
    message: result.message,
    watchlistId: input.watchlistId,
    parentId: input.parentId,
    affectedCount: result.removedCount,
  };
}

function invalidParentRemovalResult(
  input: z.infer<typeof parentRemovalInputSchema>,
  index: number,
) {
  return {
    index,
    success: false,
    code: "validation_error",
    message: "watchlistId and parentId are required.",
    watchlistId: input.watchlistId,
    parentId: input.parentId,
    affectedCount: 0,
  };
}
