import { createServerFn } from "@tanstack/react-start";
import { z } from "zod";

const actionSchema = z.object({
  watchlistId: z.number().int().positive(),
  itemId: z.number().int().positive(),
  action: z.enum(["watched", "skip"]),
});
export type CardRotationInput = z.infer<typeof actionSchema>;
const receiptSchema = actionSchema.extend({
  previousPosition: z.string().nullable(),
  appliedPosition: z.string(),
});
export type CardRotationReceipt = z.infer<typeof receiptSchema>;
export const rotateWatchlistCard = createServerFn({ method: "POST" })
  .validator((data) => actionSchema.parse(data))
  .handler(async ({ data }) => {
    const { applyCardRotation } = await import("./CardRotation.server");
    return applyCardRotation(data);
  });
export const undoWatchlistCard = createServerFn({ method: "POST" })
  .validator((data) => receiptSchema.parse(data))
  .handler(async ({ data }) => {
    const { undoCardRotation } = await import("./CardRotation.server");
    return undoCardRotation(data);
  });
