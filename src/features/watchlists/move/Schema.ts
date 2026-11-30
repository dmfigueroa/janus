import { z } from "zod";
import {
  insertionPositionSchema,
  refineInsertionAnchor,
} from "@/features/watchlists/InsertionAnchor";

export const moveInsertionPositionSchema = insertionPositionSchema;

type AnchorShape = {
  position?: z.infer<typeof moveInsertionPositionSchema>;
  referenceItemId?: number;
};

export function anchorReferenceRefinement(value: AnchorShape, context: z.RefinementCtx): void {
  refineInsertionAnchor(
    {
      positionField: "position",
      position: value.position,
      referenceItemId: value.referenceItemId,
    },
    context,
  );
}

export const moveItemToWatchlistSchema = z
  .object({
    itemId: z.number(),
    destinationWatchlistId: z.number(),
    position: moveInsertionPositionSchema.optional(),
    referenceItemId: z.number().int().positive().optional(),
  })
  .superRefine(anchorReferenceRefinement);

export type MoveItemToWatchlistInput = z.infer<typeof moveItemToWatchlistSchema>;

export const moveParentToWatchlistSchema = z
  .object({
    itemId: z.number(),
    destinationWatchlistId: z.number(),
    position: moveInsertionPositionSchema.optional(),
    referenceItemId: z.number().int().positive().optional(),
  })
  .superRefine(anchorReferenceRefinement);

export type MoveParentToWatchlistInput = z.infer<typeof moveParentToWatchlistSchema>;
