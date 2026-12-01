import { z } from "zod";

export const positiveIntIdSchema = z.number().int().positive();

export const mediaTypeSchema = z.enum([
  "movie",
  "episode",
  "game",
  "book",
  "comic",
  "anime",
  "manga",
]);

export const baseBatchResultSchema = z.object({
  index: z.number().int().nonnegative(),
  success: z.boolean(),
  code: z.string(),
  message: z.string(),
});

const nullableText = z.string().nullable();

export const storedWatchlistItemSchema = z.object({
  id: z.number(),
  watchlistId: z.number(),
  tmdbId: z.string(),
  source: z.string(),
  mediaType: mediaTypeSchema,
  title: z.string(),
  parentId: nullableText,
  parentTitle: nullableText,
  season: z.number().nullable(),
  episode: nullableText,
  posterPath: nullableText,
  releaseDate: nullableText,
  voteAverage: z.number().nullable(),
  runtime: z.number().nullable(),
  customRank: z.number().nullable(),
  isWatched: z.boolean(),
  authors: z.array(z.string()).nullable(),
  addedAt: z.string(),
});

export const watchlistSummaryOutputSchema = z.object({
  id: z.number(),
  name: z.string(),
  description: nullableText,
  itemOrderMode: z.enum(["release", "custom"]),
  createdAt: z.string(),
  updatedAt: nullableText,
  lastWatchedAt: nullableText,
  lastItemAddedAt: nullableText,
  pausedAt: nullableText,
  stats: z.object({
    totalItems: z.number(),
    watchedItems: z.number(),
    progress: z.number(),
    nextUnwatched: storedWatchlistItemSchema.nullable(),
    coverImage: nullableText,
    coverMediaType: mediaTypeSchema.nullable(),
  }),
});
