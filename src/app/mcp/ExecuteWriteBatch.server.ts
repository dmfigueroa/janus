import { serializeError, serverLogger } from "@/shared/logging/ServerLog.server";

type BatchOperationResult = { index: number; success: boolean; code: string; message: string };

export type WriteFailureContext = {
  log?: Record<string, unknown>;
  result?: Record<string, unknown>;
};

const unexpectedWriteMessage =
  "The operation failed unexpectedly. Verify its state before retrying.";

export async function executeWriteBatch<Input, Result extends BatchOperationResult>(
  inputs: readonly Input[],
  operation: (input: Input, index: number) => Result | Promise<Result>,
  toolName: string,
  errorContext?: (input: Input, index: number) => WriteFailureContext,
): Promise<Array<Result | (BatchOperationResult & Record<string, unknown>)>> {
  const results: Array<Result | (BatchOperationResult & Record<string, unknown>)> = [];
  for (const [index, input] of inputs.entries()) {
    results.push(
      await runBatchOperation({
        operationCount: inputs.length,
        input,
        index,
        operation,
        toolName,
        errorContext,
      }),
    );
  }
  return results;
}

export async function settleWrite<Result>(
  toolName: string,
  operation: () => Promise<Result>,
  context?: WriteFailureContext,
) {
  const startedAt = performance.now();
  try {
    return { ok: true as const, value: await operation() };
  } catch (error) {
    logWriteFailure(toolName, error, {
      index: 0,
      operationCount: 1,
      durationMs: elapsedMs(startedAt),
      log: context?.log,
    });
    return { ok: false as const, failure: unexpectedFailure(context) };
  }
}

async function runBatchOperation<Input, Result extends BatchOperationResult>({
  operationCount,
  input,
  index,
  operation,
  toolName,
  errorContext,
}: {
  operationCount: number;
  input: Input;
  index: number;
  operation: (input: Input, index: number) => Result | Promise<Result>;
  toolName: string;
  errorContext?: (input: Input, index: number) => WriteFailureContext;
}) {
  const startedAt = performance.now();
  try {
    return await operation(input, index);
  } catch (error) {
    const context = errorContext?.(input, index);
    logWriteFailure(toolName, error, {
      index,
      operationCount,
      durationMs: elapsedMs(startedAt),
      log: context?.log,
    });
    return { index, ...unexpectedFailure(context) };
  }
}

function unexpectedFailure(context: WriteFailureContext | undefined) {
  return {
    success: false as const,
    code: "internal_error" as const,
    message: unexpectedWriteMessage,
    ...context?.result,
  };
}

function logWriteFailure(
  toolName: string,
  error: unknown,
  details: {
    index: number;
    operationCount: number;
    durationMs: number;
    log?: Record<string, unknown>;
  },
) {
  serverLogger("error", "mcp.batch.operation_failed", {
    tool: toolName,
    index: details.index,
    operationCount: details.operationCount,
    outcome: "internal_error",
    durationMs: details.durationMs,
    error: serializeError(error),
    ...details.log,
  });
}

function elapsedMs(startedAt: number) {
  return Math.round(performance.now() - startedAt);
}
