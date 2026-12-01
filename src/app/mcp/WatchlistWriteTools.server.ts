import { registerMergeWatchlistsTool } from "./MergeWatchlistsTool.server";
import type { McpServer } from "@modelcontextprotocol/sdk/server/mcp.js";
import { z } from "zod";
import { registerBatchTool } from "./RegisterBatchTool.server";
import { createWatchlistMutation } from "@/features/watchlists/create/Mutation.server";
import { createWatchlistSchema } from "@/features/watchlists/create/Mutation";
import { updateWatchlistMutation } from "@/features/watchlists/update/Mutation.server";
import { updateWatchlistSchema } from "@/features/watchlists/update/Mutation";
import { batchResultSchema, validationErrorResult } from "./BatchResult.server";
import { registerWatchlistIdBatchTools } from "./WatchlistIdBatchTools.server";
import { registerAddMediaToWatchlistsTool } from "./AddMediaToWatchlistsTool.server";
import { registerAddCustomItemsToWatchlistsTool } from "./AddCustomItemsTool.server";
import { registerEditWatchlistItemsTool } from "./EditWatchlistItemsTool.server";
import { registerSetWatchlistItemsWatchedTool } from "./SetWatchlistItemsWatchedTool.server";
import { registerRemoveWatchlistItemsTool } from "./RemoveWatchlistItemsTool.server";
import { registerRemoveWatchlistParentsTool } from "./RemoveWatchlistParentsTool.server";
import { registerReorderWatchlistItemsTool } from "./ReorderWatchlistItemsTool.server";
import { registerSetWatchlistOrderTool } from "./SetWatchlistOrderTool.server";
import { registerMoveWatchlistItemsTool } from "./MoveWatchlistItemsTool.server";
import { registerMoveWatchlistParentsTool } from "./MoveWatchlistParentsTool.server";

const createWatchlistInputSchema = z.object({
  name: z.string().optional(),
  description: z.string().optional(),
  itemOrderMode: z.enum(["release", "custom"]).optional(),
});

const updateWatchlistInputSchema = z.object({
  watchlistId: z.number().optional().describe("Stable internal watchlist ID."),
  name: z
    .string()
    .optional()
    .describe("New name; omit to keep the existing name. Null is not allowed."),
  description: z
    .string()
    .nullable()
    .optional()
    .describe("New description; omit to keep it, or null or an empty string to clear it."),
  itemOrderMode: z
    .enum(["release", "custom"])
    .optional()
    .describe("New order mode; omit to keep the existing mode."),
});

export function registerWatchlistWriteTools(server: McpServer) {
  registerCreateWatchlists(server);
  registerUpdateWatchlists(server);
  registerWatchlistIdBatchTools(server);
  registerAddMediaToWatchlistsTool(server);
  registerAddCustomItemsToWatchlistsTool(server);
  registerEditWatchlistItemsTool(server);
  registerSetWatchlistItemsWatchedTool(server);
  registerRemoveWatchlistItemsTool(server);
  registerRemoveWatchlistParentsTool(server);
  registerReorderWatchlistItemsTool(server);
  registerSetWatchlistOrderTool(server);
  registerMoveWatchlistItemsTool(server);
  registerMoveWatchlistParentsTool(server);
  registerMergeWatchlistsTool(server);
}

function registerCreateWatchlists(server: McpServer) {
  registerBatchTool(server, {
    name: "create_watchlists",
    title: "Create watchlists",
    description:
      "Create one or more watchlists. Each requested watchlist is processed independently and returns an ordered result.",
    entriesKey: "watchlists",
    entrySchema: createWatchlistInputSchema,
    resultSchema: batchResultSchema,
    annotations: { readOnlyHint: false, destructiveHint: false },
    operation: createWatchlistResult,
  });
}

function registerUpdateWatchlists(server: McpServer) {
  registerBatchTool(server, {
    name: "update_watchlists",
    title: "Update watchlists",
    description:
      "Update one or more watchlists. Each requested watchlist is processed independently and returns an ordered result. Omit a field to keep its existing value; use null or an empty string only to clear the description. Name cannot be cleared, and each update must include at least one field to update.",
    entriesKey: "watchlists",
    entrySchema: updateWatchlistInputSchema,
    resultSchema: batchResultSchema,
    annotations: { readOnlyHint: false, destructiveHint: false },
    operation: updateWatchlistResult,
  });
}

async function createWatchlistResult(
  input: z.infer<typeof createWatchlistInputSchema>,
  index: number,
) {
  const parsedInput = createWatchlistSchema.safeParse(input);
  if (!parsedInput.success) return validationErrorResult(index, parsedInput.error);

  const watchlist = await createWatchlistMutation(parsedInput.data);
  return {
    index,
    success: true,
    code: "created",
    message: "Watchlist created.",
    watchlist: {
      id: watchlist.id,
      name: watchlist.name,
      description: watchlist.description,
      itemOrderMode: watchlist.itemOrderMode,
    },
  };
}

async function updateWatchlistResult(
  input: z.infer<typeof updateWatchlistInputSchema>,
  index: number,
) {
  const parsedInput = updateWatchlistSchema.safeParse(input);
  if (!parsedInput.success) {
    return validationErrorResult(index, parsedInput.error, watchlistIdFrom(input));
  }

  const result = await updateWatchlistMutation(parsedInput.data);
  if (!result.success) {
    return {
      index,
      success: false,
      code: "not_found",
      message: result.message,
      watchlistId: parsedInput.data.watchlistId,
    };
  }

  return {
    index,
    success: true,
    code: "updated",
    message: "Watchlist updated.",
    watchlistId: parsedInput.data.watchlistId,
  };
}

function watchlistIdFrom(input: unknown) {
  if (!input || typeof input !== "object" || !("watchlistId" in input)) return undefined;
  return typeof input.watchlistId === "number" ? input.watchlistId : undefined;
}
