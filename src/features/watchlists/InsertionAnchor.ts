import { z } from "zod";
import type { InsertionPosition, WatchlistItemOrderMode } from "@/features/watchlists/Order";
import { CUSTOM_ORDER_INSERTION_REQUIRED_MESSAGE } from "@/features/watchlists/add/Constants";

export const insertionPositionSchema = z.enum(["beginning", "end", "before", "after"]);

export type InsertionAnchorPosition = z.infer<typeof insertionPositionSchema>;

export function isAnchorPosition(
  position: InsertionPosition | InsertionAnchorPosition | undefined,
): position is "before" | "after" {
  return position === "before" || position === "after";
}

export type DestinationOrderModeFailure = {
  code: "insertion_choice_required" | "not_custom_mode";
  message: string;
};

export function validateDestinationOrderMode(
  itemOrderMode: WatchlistItemOrderMode,
  position: InsertionPosition | InsertionAnchorPosition | undefined,
): DestinationOrderModeFailure | null {
  if (isAnchorPosition(position)) {
    return anchorRequiresCustomMode(itemOrderMode);
  }
  return customModeRequiresPosition(itemOrderMode, position);
}

function anchorRequiresCustomMode(
  itemOrderMode: WatchlistItemOrderMode,
): DestinationOrderModeFailure | null {
  return itemOrderMode === "custom" ? null : notCustomModeFailure();
}

function customModeRequiresPosition(
  itemOrderMode: WatchlistItemOrderMode,
  position: InsertionPosition | InsertionAnchorPosition | undefined,
): DestinationOrderModeFailure | null {
  return itemOrderMode === "custom" && !position ? insertionChoiceRequiredFailure() : null;
}

function notCustomModeFailure(): DestinationOrderModeFailure {
  return {
    code: "not_custom_mode",
    message: "Anchored insertion is only available in custom mode.",
  };
}

function insertionChoiceRequiredFailure(): DestinationOrderModeFailure {
  return {
    code: "insertion_choice_required",
    message: CUSTOM_ORDER_INSERTION_REQUIRED_MESSAGE,
  };
}

type AnchorRefinementConfig = {
  positionField: "position" | "insertionPosition";
  position: InsertionPosition | InsertionAnchorPosition | undefined;
  referenceItemId: number | undefined;
};

export function refineInsertionAnchor(config: AnchorRefinementConfig, context: z.RefinementCtx) {
  if (isAnchorPosition(config.position)) {
    requireReferenceItemId(config, context);
    return;
  }
  forbidReferenceItemId(config, context);
}

function requireReferenceItemId(config: AnchorRefinementConfig, context: z.RefinementCtx) {
  if (config.referenceItemId !== undefined) {
    return;
  }
  context.addIssue({
    code: z.ZodIssueCode.custom,
    path: ["referenceItemId"],
    message: `referenceItemId is required when ${config.positionField} is before or after.`,
  });
}

function forbidReferenceItemId(config: AnchorRefinementConfig, context: z.RefinementCtx) {
  if (config.referenceItemId === undefined) {
    return;
  }
  context.addIssue({
    code: z.ZodIssueCode.custom,
    path: ["referenceItemId"],
    message: `referenceItemId may only be set when ${config.positionField} is before or after.`,
  });
}
