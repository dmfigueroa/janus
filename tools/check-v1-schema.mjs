import { execFile } from "node:child_process";
import { readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";

const execFileAsync = promisify(execFile);
const repositoryRoot = fileURLToPath(new URL("../", import.meta.url));
const captureScript = fileURLToPath(new URL("../v2/tools/capture-v1-schema.cjs", import.meta.url));
const committedSchemaPath = fileURLToPath(
  new URL("../v2/src/database/v1-schema.json", import.meta.url),
);

function sortValue(value) {
  if (Array.isArray(value)) {
    return value.map(sortValue);
  }
  if (value !== null && typeof value === "object") {
    return Object.fromEntries(
      Object.keys(value)
        .sort()
        .map((key) => [key, sortValue(value[key])]),
    );
  }
  return value;
}

export function schemasMatch(captured, committed) {
  return JSON.stringify(sortValue(captured)) === JSON.stringify(sortValue(committed));
}

async function checkSchemaFreshness() {
  let captured;
  try {
    const { stdout } = await execFileAsync(process.execPath, [captureScript], {
      cwd: repositoryRoot,
    });
    captured = JSON.parse(stdout);
  } catch (error) {
    const detail = error instanceof Error ? error.message : String(error);
    console.error(`Failed to capture the v1 schema: ${detail}`);
    process.exitCode = 1;
    return;
  }

  const committed = JSON.parse(await readFile(committedSchemaPath, "utf8"));
  if (!schemasMatch(captured, committed)) {
    console.error(
      "v2/src/database/v1-schema.json is stale. Reconcile the v1 schema change, then regenerate the file with `node v2/tools/capture-v1-schema.cjs`.",
    );
    process.exitCode = 1;
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  await checkSchemaFreshness();
}
