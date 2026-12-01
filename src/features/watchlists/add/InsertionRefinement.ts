import { z } from "zod";
import { refineInsertionAnchor } from "@/features/watchlists/InsertionAnchor";
import { addToWatchlistInsertionPositionSchema } from "./Mutation";

type InsertionPositionInput = z.infer<typeof addToWatchlistInsertionPositionSchema>;

export type AnchorRefinementShape = {
  insertionPosition?: InsertionPositionInput;
  referenceItemId?: number;
};

export function anchorInsertionRefinement(
  value: AnchorRefinementShape,
  context: z.RefinementCtx,
): void {
  refineInsertionAnchor(
    {
      positionField: "insertionPosition",
      position: value.insertionPosition,
      referenceItemId: value.referenceItemId,
    },
    context,
  );
}
