import { readdir, readFile } from "node:fs/promises";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const v2SourceDirectory = fileURLToPath(new URL("../v2/src/", import.meta.url));
const MAX_CODE_LINES = 300;

const LEGACY_LINE_BUDGETS = {
  "features/watchlists/mcp/batched.rs": 957,
  "features/search/web.rs": 862,
  "features/watchlists/mcp/media.rs": 769,
  "features/watchlists/write.rs": 696,
  "features/watchlists/web.rs": 642,
  "features/watchlists/lifecycle_http.rs": 535,
  "features/watchlists/mcp/paged.rs": 463,
  "features/watchlists/discovery/items.rs": 413,
  "features/watchlists/browse.rs": 376,
  "features/watchlists/timeline.rs": 301,
};

export function countRustCodeLines(source) {
  return source.split(/\r?\n/).filter((line) => {
    const trimmed = line.trim();
    return trimmed.length > 0 && !trimmed.startsWith("//");
  }).length;
}

async function listRustFiles(directory) {
  const entries = await readdir(directory, { withFileTypes: true });
  const nested = await Promise.all(
    entries.map((entry) => {
      const fullPath = join(directory, entry.name);
      if (entry.isDirectory()) return listRustFiles(fullPath);
      return entry.name.endsWith(".rs") ? [fullPath] : [];
    }),
  );
  return nested.flat();
}

async function runCheck() {
  const files = await listRustFiles(v2SourceDirectory);
  const violations = (
    await Promise.all(
      files.map(async (filePath) => {
        const relativePath = relative(v2SourceDirectory, filePath).replaceAll("\\", "/");
        const lines = countRustCodeLines(await readFile(filePath, "utf8"));
        const limit = LEGACY_LINE_BUDGETS[relativePath] ?? MAX_CODE_LINES;
        if (lines <= limit) return null;
        return `v2/src/${relativePath}: ${lines} code lines exceeds limit of ${limit}. Split by responsibility.`;
      }),
    )
  ).filter(Boolean);

  if (violations.length > 0) {
    console.error(violations.join("\n"));
    process.exitCode = 1;
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  await runCheck();
}
