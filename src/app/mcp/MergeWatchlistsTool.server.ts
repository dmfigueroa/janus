import type { McpServer } from "@modelcontextprotocol/sdk/server/mcp.js";
import { z } from "zod";
import type { WriteFailureContext } from "./ExecuteWriteBatch.server";
import { baseBatchResultSchema } from "./McpSchemas.server";
import { registerBatchTool } from "./RegisterBatchTool.server";
import {
  mergeWatchlistsSchema,
  type MergeWatchlistsInput,
} from "@/features/watchlists/merge/Mutation";
import { mergeWatchlistsMutation } from "@/features/watchlists/merge/Mutation.server";
const mergeInputSchema = z.object({
  sourceWatchlistIds: z.array(z.number()).optional(),
  targetWatchlistId: z.number().optional(),
  newWatchlistName: z.string().optional(),
});

const mergeResultSchema = baseBatchResultSchema.extend({
  targetWatchlistId: z.number().optional(),
  deletedSourceWatchlistIds: z.array(z.number()).optional(),
});

type RawMcpMergeInput = z.infer<typeof mergeInputSchema>;

const TARGET_REQUIRED_MESSAGE =
  "Provide either an existing target watchlist ID or a new target name.";

const mergeFailureMessage = "The merge failed. No changes were made for this operation.";

export function registerMergeWatchlistsTool(server: McpServer) {
  registerBatchTool(server, {
    name: "merge_watchlists",
    title: "Merge watchlists",
    description:
      "Merge explicit source watchlists into an existing target or a newly named target. Non-target source watchlists are permanently deleted. Each merge is atomic and processed independently in order; failures leave that merge unchanged. Do not retry a successful merge because its sources no longer exist.",
    entriesKey: "merges",
    entrySchema: mergeInputSchema,
    resultSchema: mergeResultSchema,
    annotations: { readOnlyHint: false, destructiveHint: true, idempotentHint: false },
    operation: mergeResult,
    errorContext: mergeFailureContext,
  });
}

function buildMcpMergeTarget(merge: RawMcpMergeInput) {
  const hasExisting = merge.targetWatchlistId !== undefined;
  const hasNew = merge.newWatchlistName !== undefined;
  if (hasExisting === hasNew) return null;
  return hasExisting
    ? { kind: "existing" as const, watchlistId: merge.targetWatchlistId }
    : { kind: "new" as const, name: merge.newWatchlistName };
}

function firstMergeIssue(issues: ReadonlyArray<{ message: string }>) {
  return issues[0]?.message ?? TARGET_REQUIRED_MESSAGE;
}

function parseValidatedMerge(
  sourceWatchlistIds: number[],
  target: NonNullable<ReturnType<typeof buildMcpMergeTarget>>,
) {
  const parsed = mergeWatchlistsSchema.safeParse({ sourceWatchlistIds, target });
  if (!parsed.success) {
    return { success: false as const, message: firstMergeIssue(parsed.error.issues) };
  }
  return { success: true as const, data: parsed.data };
}

function parseMcpMergeInput(
  merge: RawMcpMergeInput,
): { success: true; data: MergeWatchlistsInput } | { success: false; message: string } {
  const parsedFields = mergeInputSchema.safeParse(merge);
  if (!parsedFields.success)
    return { success: false, message: firstMergeIssue(parsedFields.error.issues) };
  const target = buildMcpMergeTarget(parsedFields.data);
  if (!target) return { success: false, message: TARGET_REQUIRED_MESSAGE };
  return parseValidatedMerge(parsedFields.data.sourceWatchlistIds ?? [], target);
}

function mergeFailureContext(merge: RawMcpMergeInput): WriteFailureContext {
  return {
    log: { operation: "merge_watchlists", targetWatchlistId: targetWatchlistIdFrom(merge) },
    result: { message: mergeFailureMessage },
  };
}

function targetWatchlistIdFrom(merge: unknown) {
  if (!merge || typeof merge !== "object" || !("targetWatchlistId" in merge)) return undefined;
  return merge.targetWatchlistId;
}

async function mergeResult(merge: RawMcpMergeInput, index: number) {
  const parsed = parseMcpMergeInput(merge);
  if (!parsed.success) {
    return { index, success: false, code: "validation_error", message: parsed.message };
  }

  const result = await mergeWatchlistsMutation(parsed.data);
  if (!result.success) return { index, ...result };
  return {
    index,
    success: true,
    code: "merged",
    message: "Watchlists merged.",
    targetWatchlistId: result.targetId,
    deletedSourceWatchlistIds: [...new Set(parsed.data.sourceWatchlistIds)].filter(
      (id) => id !== result.targetId,
    ),
  };
}
