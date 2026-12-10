import { readdir, readFile } from "node:fs/promises";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const v2SourceDirectory = fileURLToPath(new URL("../v2/src/", import.meta.url));
const WATCHLIST_STORAGE_PATH = "features/watchlists/storage.rs";
const RAW_WATCHLIST_UPDATE = /\bUPDATE\s+watchlists\s+SET\b/i;

export function checkWatchlistUpdates(relativePath, source) {
  if (relativePath === WATCHLIST_STORAGE_PATH) return [];
  if (!RAW_WATCHLIST_UPDATE.test(source)) return [];
  return [
    `v2/src/${relativePath}: Route UPDATE watchlists writes through features::watchlists::storage::update_watchlist_statement (or stamp_last_added) so updated_at = CURRENT_TIMESTAMP is never omitted.`,
  ];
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
        return checkWatchlistUpdates(relativePath, await readFile(filePath, "utf8"));
      }),
    )
  ).flat();

  if (violations.length > 0) {
    console.error(violations.join("\n"));
    process.exitCode = 1;
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  await runCheck();
}
