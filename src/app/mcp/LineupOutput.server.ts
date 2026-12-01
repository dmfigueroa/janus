import { z } from "zod";
import { lineupReferenceSchema, lineupSystemKeys } from "@/features/lineups/LineupReference";
import { baseBatchResultSchema, watchlistSummaryOutputSchema } from "./McpSchemas.server";

const lineupIdentitySchema = z.object({
  id: z.number(),
  name: z.string(),
  enabled: z.boolean(),
  rank: z.number(),
});

const watchlistSummaries = z.array(watchlistSummaryOutputSchema);

export const lineupSchema = z.discriminatedUnion("kind", [
  lineupIdentitySchema.extend({
    kind: z.literal("system"),
    systemKey: z.enum(lineupSystemKeys),
    reference: lineupReferenceSchema,
    eligibleWatchlists: watchlistSummaries,
    eligibleCount: z.number(),
  }),
  lineupIdentitySchema.extend({
    kind: z.literal("custom"),
    systemKey: z.null(),
    reference: lineupReferenceSchema,
    configuredWatchlists: watchlistSummaries,
    configuredCount: z.number(),
    eligibleWatchlists: watchlistSummaries,
    eligibleCount: z.number(),
  }),
]);

export const lineupBatchResultSchema = baseBatchResultSchema.extend({
  id: z.number().optional(),
  field: z.string().optional(),
});

export const lineupCommandResultSchema = z.object({
  success: z.boolean(),
  code: z.string().optional(),
  message: z.string().optional(),
  field: z.string().optional(),
});
