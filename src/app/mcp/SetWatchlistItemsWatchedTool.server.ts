import type { McpServer } from "@modelcontextprotocol/sdk/server/mcp.js";
import { z } from "zod";
import { setWatchedStateMutation } from "@/features/watchlists/lifecycle/WatchlistLifecycle.server";
import { baseBatchResultSchema } from "./McpSchemas.server";
import { registerBatchTool } from "./RegisterBatchTool.server";

const watchedUpdateResultSchema = baseBatchResultSchema.extend({
  watchlistItemId: z.number().optional(),
});

const watchedUpdateInputSchema = z.object({
  watchlistItemId: z.number().optional(),
  isWatched: z.boolean().optional(),
  updateWatchlistRecency: z.boolean().optional(),
});

const watchedUpdateCommandSchema = z.object({
  watchlistItemId: z.number(),
  isWatched: z.boolean(),
  updateWatchlistRecency: z.boolean().optional(),
});

export function registerSetWatchlistItemsWatchedTool(server: McpServer) {
  registerBatchTool(server, {
    name: "set_watchlist_items_watched",
    title: "Set watchlist items watched state",
    description:
      "Set watched state for one or more watchlist items by ID. Returns ordered, independent results. Recency updates only when an item changes to watched, unless disabled.",
    entriesKey: "updates",
    entrySchema: watchedUpdateInputSchema,
    resultSchema: watchedUpdateResultSchema,
    annotations: { readOnlyHint: false, destructiveHint: false, idempotentHint: false },
    operation: setWatchedResult,
  });
}

async function setWatchedResult(input: z.infer<typeof watchedUpdateInputSchema>, index: number) {
  const parsed = watchedUpdateCommandSchema.safeParse(input);
  if (!parsed.success) return invalidWatchedUpdateResult(input, index);

  const result = await setWatchedStateMutation({
    itemId: parsed.data.watchlistItemId,
    isWatched: parsed.data.isWatched,
    updateWatchlistRecency: parsed.data.updateWatchlistRecency,
  });
  if (!result.success) return watchedNotFoundResult(index, input, result.message);

  return {
    index,
    success: true,
    code: "watched_updated",
    message: "Watchlist item watched state updated.",
    watchlistItemId: input.watchlistItemId,
  };
}

function invalidWatchedUpdateResult(
  input: z.infer<typeof watchedUpdateInputSchema>,
  index: number,
) {
  return {
    index,
    success: false,
    code: "validation_error",
    message: "watchlistItemId and isWatched are required.",
    watchlistItemId: input.watchlistItemId,
  };
}

function watchedNotFoundResult(
  index: number,
  input: z.infer<typeof watchedUpdateInputSchema>,
  message: string,
) {
  return {
    index,
    success: false,
    code: "not_found",
    message,
    watchlistItemId: input.watchlistItemId,
  };
}
