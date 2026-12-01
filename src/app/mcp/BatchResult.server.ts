import { z } from "zod";
import { baseBatchResultSchema } from "./McpSchemas.server";

export const watchlistSchema = z.object({
  id: z.number(),
  name: z.string(),
  description: z.string().nullable(),
  itemOrderMode: z.enum(["release", "custom"]),
});

export const batchResultSchema = baseBatchResultSchema.extend({
  watchlistId: z.number().optional(),
  watchlist: watchlistSchema.optional(),
});

export function entryValidationMessage(error: z.ZodError, fallback: string) {
  const anchorIssue = error.issues.find((issue) => issue.path[0] === "referenceItemId");
  return anchorIssue?.message ?? fallback;
}

const validationMessageOverrides: Record<string, string> = {
  "name:Required": "Name is required",
};

export function validationErrorResult(index: number, error: z.ZodError, watchlistId?: number) {
  return {
    index,
    success: false,
    code: "validation_error",
    message: validationMessage(error),
    watchlistId,
  };
}

export function validationMessage(error: z.ZodError) {
  const issue = error.issues[0]!;
  return validationMessageOverrides[`${issue.path[0]}:${issue.message}`] ?? issue.message;
}
