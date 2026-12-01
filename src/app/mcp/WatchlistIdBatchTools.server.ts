import type { McpServer } from "@modelcontextprotocol/sdk/server/mcp.js";
import type { ZodError } from "zod";
import { deleteWatchlistMutation } from "@/features/watchlists/delete/DeleteWatchlist.server";
import { skipWatchlistMutation } from "@/features/watchlists/lifecycle/WatchlistLifecycle.server";
import { batchResultSchema, validationErrorResult } from "./BatchResult.server";
import { positiveIntIdSchema } from "./McpSchemas.server";
import { registerBatchTool } from "./RegisterBatchTool.server";

export function registerWatchlistIdBatchTools(server: McpServer) {
  registerDeleteWatchlists(server);
  registerSkipWatchlists(server);
}

function registerDeleteWatchlists(server: McpServer) {
  registerBatchTool(server, {
    name: "delete_watchlists",
    title: "Delete watchlists",
    description:
      "Permanently delete one or more watchlists and their watchlist items. Each requested watchlist is processed independently and returns an ordered result.",
    entriesKey: "watchlistIds",
    entrySchema: positiveIntIdSchema,
    resultSchema: batchResultSchema,
    annotations: { readOnlyHint: false, destructiveHint: true },
    operation: deleteWatchlistResult,
  });
}

function registerSkipWatchlists(server: McpServer) {
  registerBatchTool(server, {
    name: "skip_watchlists",
    title: "Skip watchlists",
    description:
      "Skip one or more watchlists using Janus's existing recency behavior. Each requested watchlist is processed independently and returns an ordered result.",
    entriesKey: "watchlistIds",
    entrySchema: positiveIntIdSchema,
    resultSchema: batchResultSchema,
    annotations: { readOnlyHint: false, destructiveHint: false },
    operation: skipWatchlistResult,
  });
}

async function deleteWatchlistResult(watchlistId: number, index: number) {
  const parsedId = positiveIntIdSchema.safeParse(watchlistId);
  if (!parsedId.success) return invalidWatchlistId(index, parsedId.error, watchlistId);
  const result = await deleteWatchlistMutation({ id: parsedId.data });
  if (!result.success) return missingWatchlist(index, parsedId.data, result.message);
  return {
    index,
    success: true,
    code: "deleted",
    message: "Watchlist deleted.",
    watchlistId: parsedId.data,
  };
}

async function skipWatchlistResult(watchlistId: number, index: number) {
  const parsedId = positiveIntIdSchema.safeParse(watchlistId);
  if (!parsedId.success) return invalidWatchlistId(index, parsedId.error, watchlistId);
  const result = await skipWatchlistMutation({ watchlistId: parsedId.data });
  if (!result.success) {
    return {
      index,
      success: false,
      code: result.code,
      message: result.message,
      watchlistId: parsedId.data,
    };
  }
  return {
    index,
    success: true,
    code: "skipped",
    message: "Watchlist skipped.",
    watchlistId: parsedId.data,
  };
}

function invalidWatchlistId(index: number, error: ZodError, value: unknown) {
  return validationErrorResult(index, error, typeof value === "number" ? value : undefined);
}

function missingWatchlist(index: number, watchlistId: number, message: string) {
  return { index, success: false, code: "not_found", message, watchlistId };
}
