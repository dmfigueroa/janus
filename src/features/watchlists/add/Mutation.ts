import { createServerFn } from "@tanstack/react-start";
import { z } from "zod";
import {
  anilistIdSchema,
  comicVineIdSchema,
  googleBooksIdSchema,
  rawgIdSchema,
  tmdbIdSchema,
} from "@/integrations/ProviderIds";
import { UnifiedMediaSchema } from "@/shared/media/UnifiedMedia";
import { insertionPositionSchema } from "@/features/watchlists/InsertionAnchor";
import { anchorInsertionRefinement } from "./InsertionRefinement";

export const addToWatchlistInsertionPositionSchema = insertionPositionSchema;

const providerIdSchemaBySource = {
  google_books: googleBooksIdSchema,
  rawg: rawgIdSchema,
  comicvine: comicVineIdSchema,
  tmdb: tmdbIdSchema,
  anilist: anilistIdSchema,
  custom: null,
} as const satisfies Record<z.infer<typeof UnifiedMediaSchema>["source"], z.ZodTypeAny | null>;

type ProviderMediaIdentity = {
  id: string;
  source: z.infer<typeof UnifiedMediaSchema>["source"];
};

export const addToWatchlistSchema = z
  .object({
    watchlistId: z.number(),
    media: UnifiedMediaSchema,
    insertionPosition: addToWatchlistInsertionPositionSchema.optional(),
    referenceItemId: z.number().int().positive().optional(),
  })
  .superRefine(anchorInsertionRefinement)
  .superRefine((value, context) => {
    refineWatchlistMediaId(value.media, context);
  });

function refineWatchlistMediaId(media: ProviderMediaIdentity, context: z.RefinementCtx) {
  const schema = providerIdSchemaBySource[media.source];
  if (!schema) return;
  rejectInvalidProviderId(schema, media.id, context);
}

function rejectInvalidProviderId(schema: z.ZodTypeAny, id: string, context: z.RefinementCtx) {
  const parsed = schema.safeParse(id);
  if (parsed.success) return;
  context.addIssue({
    code: z.ZodIssueCode.custom,
    message: providerIdIssueMessage(parsed.error),
    path: ["media", "id"],
  });
}

function providerIdIssueMessage(error: z.ZodError) {
  const issue = error.issues[0];
  if (issue) return issue.message;
  return "Invalid provider id.";
}

export type AddToWatchlistInput = z.infer<typeof addToWatchlistSchema>;
export type AddToWatchlistInsertionPosition = z.infer<typeof addToWatchlistInsertionPositionSchema>;
export type WatchlistMedia = AddToWatchlistInput["media"];
export type GenericMedia = Omit<WatchlistMedia, "mediaType"> & {
  mediaType: Exclude<WatchlistMedia["mediaType"], "tv">;
};

export const addToWatchlist = createServerFn({ method: "POST" })
  .validator((data) => addToWatchlistSchema.parse(data))
  .handler(async ({ data }) => {
    const { addToWatchlistMutation } = await import("./Mutation.server");
    return addToWatchlistMutation(data);
  });
