import type { McpServer } from "@modelcontextprotocol/sdk/server/mcp.js";
import { z } from "zod";
import type { WriteFailureContext } from "./ExecuteWriteBatch.server";
import { registerBatchTool } from "./RegisterBatchTool.server";
import {
  providerMediaAdditionSchema,
  type ProviderMediaAddition,
} from "@/features/watchlists/add/AddProviderMedia";
import { addProviderMediaToWatchlist } from "@/features/watchlists/add/AddProviderMedia.server";

const mediaAdditionResultSchema = z.object({
  index: z.number().int().nonnegative(),
  success: z.boolean(),
  code: z.string(),
  message: z.string(),
  watchlistId: z.number().optional(),
  provider: z.enum(["tmdb", "rawg", "google_books", "comicvine", "anilist"]).optional(),
  providerId: z.string().optional(),
  affectedCount: z
    .number()
    .int()
    .nonnegative()
    .optional()
    .describe(
      "Number of items added when known, including 0 when an unexpected failure prevents the addition.",
    ),
});

const mediaAdditionInputSchema = z.object({
  watchlistId: z.number().optional(),
  provider: z.enum(["tmdb", "rawg", "google_books", "comicvine", "anilist"]).optional(),
  providerId: z.string().optional(),
  mediaType: z
    .enum(["movie", "tv", "episode", "game", "book", "comic", "comic_issue", "anime", "manga"])
    .optional(),
  parent: z
    .object({
      providerId: z.string().optional(),
      title: z.string().optional(),
    })
    .optional(),
  insertionPosition: z.enum(["beginning", "end", "before", "after"]).optional(),
  referenceItemId: z.number().int().positive().optional(),
});

const additionFailureMessage = "The addition failed unexpectedly.";

export function registerAddMediaToWatchlistsTool(server: McpServer) {
  registerBatchTool(server, {
    name: "add_media_to_watchlists",
    title: "Add provider-backed media to watchlists",
    description:
      'Add TMDB movies, TV, or individual episodes; RAWG games; Google Books books; or ComicVine volumes or individual issues by provider ID. Janus fetches canonical provider metadata before persisting each addition. TMDB episode additions require their parent show ID. A ComicVine item copied from read tool results (mediaType "comic" with its parent volume) adds that single issue; a "comic" addition without a parent adds the whole volume. Anime and manga additions remain unavailable. TV additions expand into episodes, and ComicVine volume additions expand into issues, so they are consequential bulk actions requiring confirmation. Each requested addition is processed independently in input order and returns an ordered result.',
    entriesKey: "additions",
    entrySchema: mediaAdditionInputSchema,
    resultSchema: mediaAdditionResultSchema,
    annotations: { readOnlyHint: false, destructiveHint: false, idempotentHint: false },
    operation: addMediaResult,
    errorContext: mediaAdditionFailureContext,
  });
}

async function addMediaResult(input: z.infer<typeof mediaAdditionInputSchema>, index: number) {
  const parsedInput = providerMediaAdditionSchema.safeParse(input);
  if (!parsedInput.success) {
    return invalidMediaAdditionResult(input, index, parsedInput.error);
  }

  return mediaAdditionResult(parsedInput.data, index);
}

function invalidMediaAdditionResult(
  input: z.infer<typeof mediaAdditionInputSchema>,
  index: number,
  error: z.ZodError,
) {
  return {
    index,
    success: false,
    code: "validation_error",
    message: error.issues[0]?.message ?? "Invalid media addition.",
    watchlistId: input.watchlistId,
    provider: input.provider,
    providerId: input.providerId,
    affectedCount: 0,
  };
}

async function mediaAdditionResult(addition: ProviderMediaAddition, index: number) {
  const result = await addProviderMediaToWatchlist(addition);
  return {
    index,
    ...result,
    watchlistId: addition.watchlistId,
    provider: addition.provider,
    providerId: addition.providerId,
  };
}

function mediaAdditionFailureContext(
  input: z.infer<typeof mediaAdditionInputSchema>,
): WriteFailureContext {
  const parsed = providerMediaAdditionSchema.safeParse(input);
  if (!parsed.success) return { result: { message: additionFailureMessage, affectedCount: 0 } };
  const { watchlistId, provider, providerId } = parsed.data;
  return {
    log: { operation: "add_media", watchlistId, provider },
    result: {
      message: additionFailureMessage,
      affectedCount: 0,
      watchlistId,
      provider,
      providerId,
    },
  };
}
