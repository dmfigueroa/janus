import { readdir, readFile } from "node:fs/promises";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const v2SourceDirectory = fileURLToPath(new URL("../src/", import.meta.url));
const v2TestsDirectory = fileURLToPath(new URL("../tests/", import.meta.url));
const composeFilePath = fileURLToPath(new URL("../deploy/compose.yaml", import.meta.url));
const WATCHLIST_STORAGE_PATH = "features/watchlists/storage.rs";
const RAW_WATCHLIST_UPDATE = /\bUPDATE\s+watchlists\s+SET\b/i;
const DIRECT_ORM_WATCHLIST_UPDATE =
  /\bwatchlists::Entity::update(?:_many)?\b|\bQuery::update\(\)[\s\S]{0,120}\.table\(\s*watchlists::Entity\s*\)/;
const PROVIDER_KEY_PATTERN = /ApiKey::Environment\(\s*"([A-Z0-9_]+)"\s*\)/g;

export function checkWatchlistUpdates(relativePath, source) {
  if (relativePath === WATCHLIST_STORAGE_PATH) return [];
  if (!RAW_WATCHLIST_UPDATE.test(source) && !DIRECT_ORM_WATCHLIST_UPDATE.test(source)) return [];
  return [
    `src/${relativePath}: Route watchlist UPDATE writes through features::watchlists::storage::update_watchlists (or stamp_last_added) so updated_at = CURRENT_TIMESTAMP is never omitted.`,
  ];
}

export function extractProviderEnvKeys(integrationSources) {
  return [
    ...new Set(
      integrationSources.flatMap((source) =>
        Array.from(source.matchAll(PROVIDER_KEY_PATTERN), ([, key]) => key),
      ),
    ),
  ];
}

function nextComposeSection(section, line) {
  if (/^  v2:\s*$/.test(line)) return "v2";
  if (/^\S|^  \S/.test(line)) return "none";
  if (section === "v2" && /^    environment:\s*$/.test(line)) return "env";
  if (section === "env" && /^    \S/.test(line)) return "v2";
  return section;
}

function v2EnvironmentKeys(composeSource) {
  let section = "none";
  const keys = new Set();
  for (const line of composeSource.split(/\r?\n/)) {
    section = nextComposeSection(section, line);
    const key = section === "env" ? line.match(/^      ([A-Z0-9_]+):/)?.[1] : null;
    if (key) keys.add(key);
  }
  return keys;
}

export function checkComposeProviderKeys(providerKeys, composeSource) {
  const presentKeys = v2EnvironmentKeys(composeSource);
  return providerKeys
    .filter((key) => !presentKeys.has(key))
    .map(
      (key) =>
        `deploy/compose.yaml: Provider key ${key} read via ApiKey::Environment("${key}") in src/integrations/ must be forwarded under services.v2.environment (for example \`${key}: \${${key}:-}\`).`,
    );
}

export function checkIntegrationTestLayout(testRootEntries) {
  return testRootEntries
    .filter((name) => name.endsWith(".rs"))
    .sort()
    .map(
      (name) =>
        `tests/${name}: Top-level Rust integration test files compile a separate binary each. Move it under tests/integration/ and declare it in tests/integration/main.rs.`,
    );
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
  const [files, composeSource, testRootEntries] = await Promise.all([
    listRustFiles(v2SourceDirectory),
    readFile(composeFilePath, "utf8"),
    readdir(v2TestsDirectory),
  ]);
  const entries = await Promise.all(
    files.map(async (filePath) => [
      relative(v2SourceDirectory, filePath).replaceAll("\\", "/"),
      await readFile(filePath, "utf8"),
    ]),
  );
  const updateViolations = entries.flatMap(([relativePath, source]) =>
    checkWatchlistUpdates(relativePath, source),
  );
  const integrationSources = entries
    .filter(([relativePath]) => relativePath.startsWith("integrations/"))
    .map(([, source]) => source);
  const composeViolations = checkComposeProviderKeys(
    extractProviderEnvKeys(integrationSources),
    composeSource,
  );
  const testLayoutViolations = checkIntegrationTestLayout(testRootEntries);
  const violations = [...updateViolations, ...composeViolations, ...testLayoutViolations];

  if (violations.length > 0) {
    console.error(violations.join("\n"));
    process.exitCode = 1;
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  await runCheck();
}
