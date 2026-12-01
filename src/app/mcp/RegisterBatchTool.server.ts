import type { McpServer } from "@modelcontextprotocol/sdk/server/mcp.js";
import { z, type ZodTypeAny } from "zod";
import { executeWriteBatch, type WriteFailureContext } from "./ExecuteWriteBatch.server";
import { asMcpContent } from "./McpToolResponse.server";

type BatchAnnotations = {
  readOnlyHint?: boolean;
  destructiveHint?: boolean;
  idempotentHint?: boolean;
};

type BatchHandlerResult = { index: number; success: boolean; code: string; message: string };

export type BatchToolRegistration<Entry> = {
  name: string;
  title: string;
  description: string;
  entriesKey: string;
  entrySchema: z.ZodType<Entry>;
  resultSchema: ZodTypeAny;
  annotations?: BatchAnnotations;
  operation: (entry: Entry, index: number) => BatchHandlerResult | Promise<BatchHandlerResult>;
  errorContext?: (entry: Entry, index: number) => WriteFailureContext;
};

export function acceptBatchEntry<Schema extends z.ZodTypeAny>(entrySchema: Schema) {
  return entrySchema.catch((context: { input: unknown }) => context.input as z.infer<Schema>);
}

export function registerBatchTool<Entry>(server: McpServer, config: BatchToolRegistration<Entry>) {
  server.registerTool(config.name, toolDefinition(config), (args) =>
    runRegisteredBatch(config, args),
  );
}

function toolDefinition<Entry>({
  title,
  description,
  entriesKey,
  entrySchema,
  resultSchema,
  annotations,
}: BatchToolRegistration<Entry>) {
  return {
    title,
    description,
    inputSchema: {
      [entriesKey]: z.array(acceptBatchEntry(entrySchema)).min(1),
    },
    outputSchema: { results: z.array(resultSchema) },
    annotations,
  };
}

async function runRegisteredBatch<Entry>(
  config: BatchToolRegistration<Entry>,
  args: Record<string, Entry[] | undefined>,
) {
  const entries = args[config.entriesKey] ?? [];
  const results = await executeWriteBatch(
    entries,
    config.operation,
    config.name,
    config.errorContext,
  );
  return asMcpContent({
    results: results.map((result) => conformBatchResult(result, config.resultSchema)),
  });
}

function conformBatchResult(result: unknown, schema: ZodTypeAny) {
  const parsed = schema.safeParse(result);
  if (parsed.success) return result;
  const conforming = omitInvalidOptionalFields(result, schema, parsed.error);
  if (!conforming) return result;
  return schema.safeParse(conforming).success ? conforming : result;
}

function omitInvalidOptionalFields(result: unknown, schema: ZodTypeAny, parseError: z.ZodError) {
  if (!isRecord(result) || !(schema instanceof z.ZodObject)) return undefined;
  const invalidKeys = new Set(
    parseError.issues.flatMap((issue) => optionalIssueKey(schema, issue.path[0])),
  );
  if (invalidKeys.size === 0) return undefined;
  return Object.fromEntries(Object.entries(result).filter(([key]) => !invalidKeys.has(key)));
}

function optionalIssueKey(schema: z.ZodObject<z.ZodRawShape>, key: PropertyKey) {
  if (typeof key !== "string") return [];
  return schema.shape[key] instanceof z.ZodOptional ? [key] : [];
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}
