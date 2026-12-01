import type { McpServer } from "@modelcontextprotocol/sdk/server/mcp.js";
import { z } from "zod";
import { registerBatchTool } from "./RegisterBatchTool.server";
import {
  customItemAdditionSchema,
  type CustomItemAddition,
} from "@/features/watchlists/add/AddCustomItem";
import { addCustomItemToWatchlist } from "@/features/watchlists/add/AddCustomItem.server";
const customItemAdditionResultSchema = z.object({
  index: z.number().int().nonnegative(),
  success: z.boolean(),
  code: z.string(),
  message: z.string(),
  watchlistId: z.number().optional(),
  mediaType: z.enum(["movie", "tv", "episode", "book", "game", "comic"]).optional(),
  affectedCount: z
    .number()
    .int()
    .nonnegative()
    .optional()
    .describe(
      "Number of items added when known; omitted when an unexpected failure leaves the count unknown.",
    ),
});

const customItemAdditionInputSchema = z.object({
  watchlistId: z.number().optional(),
  title: z.string().optional(),
  mediaType: z.enum(["movie", "tv", "episode", "book", "game", "comic"]).optional(),
  year: z.string().optional(),
  releaseDate: z.string().optional(),
  parentTitle: z.string().optional(),
  episode: z.string().optional(),
  insertionPosition: z.enum(["beginning", "end", "before", "after"]).optional(),
  referenceItemId: z.number().int().positive().optional(),
});

export function registerAddCustomItemsToWatchlistsTool(server: McpServer) {
  registerBatchTool(server, {
    name: "add_custom_items_to_watchlists",
    title: "Add custom watchlist items without a provider source",
    description:
      "Add one or more manually described items (movie, episode, TV, book, game, or comic) to watchlists without a provider ID. Janus stores supplied metadata directly and does not fetch canonical metadata. Custom episodes require a series title and episode label. Custom TV items are rejected because TV shows must come from TMDB so Janus can expand them into episodes. Custom-ordered destinations require an explicit insertion position. Each requested addition is processed independently and returns an ordered result.",
    entriesKey: "items",
    entrySchema: customItemAdditionInputSchema,
    resultSchema: customItemAdditionResultSchema,
    annotations: { readOnlyHint: false, destructiveHint: false, idempotentHint: false },
    operation: addCustomItemResult,
  });
}

async function addCustomItemResult(
  input: z.infer<typeof customItemAdditionInputSchema>,
  index: number,
) {
  const parsedInput = customItemAdditionSchema.safeParse(input);
  if (!parsedInput.success) {
    return invalidCustomItemAdditionResult(input, index, parsedInput.error);
  }

  return customItemResult(parsedInput.data, index);
}

function invalidCustomItemAdditionResult(
  input: z.infer<typeof customItemAdditionInputSchema>,
  index: number,
  error: z.ZodError,
) {
  return {
    index,
    success: false,
    code: "validation_error",
    message: error.issues[0]?.message ?? "Invalid custom item addition.",
    watchlistId: input.watchlistId,
    mediaType: input.mediaType,
    affectedCount: 0,
  };
}

async function customItemResult(addition: CustomItemAddition, index: number) {
  const result = await addCustomItemToWatchlist(addition);
  return {
    index,
    ...result,
    watchlistId: addition.watchlistId,
    mediaType: addition.mediaType,
  };
}
