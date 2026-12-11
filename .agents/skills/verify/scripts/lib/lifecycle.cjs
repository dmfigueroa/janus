const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");
const {
  booleanOption,
  currentGitHead,
  defaultRunId,
  evidenceDirectoryFor,
  readState,
  repoRoot,
  requireRunId,
  runtimeDirectoryFor,
  sanitizeRunId,
  stringOption,
  writeState,
} = require("./paths.cjs");
const { reserveFreePort, spawnDetached, stopRecordedPid, waitForReady } = require("./process.cjs");

function assertDependenciesInstalled() {
  const sqliteDirectory = path.join(repoRoot, "node_modules", "better-sqlite3");
  if (!fs.existsSync(sqliteDirectory)) {
    throw new Error(
      `Root dependencies are missing. Run "bash tools/pinned-node.sh pnpm install --frozen-lockfile" from ${repoRoot}.`,
    );
  }
}

function parsePort(explicit, flagName) {
  const port = Number(explicit);
  if (!Number.isInteger(port) || port <= 0) {
    throw new Error(`Invalid port for --${flagName}: "${explicit}".`);
  }
  return port;
}

async function resolvePort(options, flagName) {
  const explicit = stringOption(options, flagName, "");
  return explicit ? parsePort(explicit, flagName) : reserveFreePort();
}

function applyBaselineAndSeed(databasePath, skipSeed) {
  const Database = require("better-sqlite3");
  const baselineSql = fs.readFileSync(
    path.join(repoRoot, "v2", "src", "database", "baseline.sql"),
    "utf8",
  );
  fs.mkdirSync(path.dirname(databasePath), { recursive: true });
  const sqlite = new Database(databasePath);
  try {
    sqlite.exec(baselineSql);
  } finally {
    sqlite.close();
  }
  if (!skipSeed) {
    const { seedDemo } = require(path.join(repoRoot, "v2/tests/demo-fixture.cjs"));
    const database = new Database(databasePath);
    try {
      seedDemo(database);
    } finally {
      database.close();
    }
  }
}

function buildV2Binary() {
  const cargo = process.env.CARGO || "cargo";
  execFileSync(cargo, ["build", "--manifest-path", "v2/Cargo.toml", "--locked"], {
    cwd: repoRoot,
    stdio: "inherit",
  });
}

function ensureV2Binary(skipBuild) {
  const binaryPath = path.join(repoRoot, "v2", "target", "debug", "janus-v2");
  if (!skipBuild || !fs.existsSync(binaryPath)) buildV2Binary();
  return binaryPath;
}

async function fetchText(url, headers) {
  try {
    const response = await fetch(url, { headers });
    return { ok: response.ok, status: response.status, body: await response.text() };
  } catch {
    return { ok: false, status: 0, body: "" };
  }
}

async function checkV2Ready(baseUrl) {
  const ready = await fetchText(`${baseUrl}/health/ready`, {});
  if (!ready.ok || !ready.body.includes("Database compatibility validated")) return false;
  const list = await fetchText(`${baseUrl}/watchlists`, { Accept: "application/json" });
  return list.ok;
}

async function startV2(state, options) {
  const binaryPath = ensureV2Binary(booleanOption(options, "no-build"));
  const port = await resolvePort(options, "v2-port");
  state.v2Url = `http://127.0.0.1:${port}`;
  state.v2Log = path.join(state.runtimeDirectory, "v2.log");
  state.v2Pid = spawnDetached(
    binaryPath,
    [],
    path.join(repoRoot, "v2"),
    { ...process.env, DATABASE_URL: state.databasePath, JANUS_V2_BIND: `127.0.0.1:${port}` },
    state.v2Log,
  );
  await waitForReady("janus-v2", state.v2Pid, state.v2Log, () => checkV2Ready(state.v2Url), 30_000);
}

function initialState(options) {
  const runId = sanitizeRunId(stringOption(options, "run-id", defaultRunId()));
  const runtimeDirectory = runtimeDirectoryFor(runId);
  const evidenceDirectory = evidenceDirectoryFor(runId, stringOption(options, "evidence-dir", ""));
  fs.mkdirSync(runtimeDirectory, { recursive: true });
  fs.mkdirSync(evidenceDirectory, { recursive: true });
  return {
    runId,
    gitHead: currentGitHead(),
    startedAt: new Date().toISOString(),
    runtimeDirectory,
    evidenceDirectory,
    databasePath: path.join(runtimeDirectory, "janus.sqlite"),
    v2Url: null,
    v2Pid: null,
    v2Log: null,
  };
}

async function launch(options) {
  assertDependenciesInstalled();
  const state = initialState(options);
  const skipSeed = booleanOption(options, "empty-db");
  try {
    applyBaselineAndSeed(state.databasePath, skipSeed);
    await startV2(state, options);
    writeState(state);
    return state;
  } catch (error) {
    await stopRecordedPid(state.v2Pid);
    fs.rmSync(state.runtimeDirectory, { recursive: true, force: true });
    throw error;
  }
}

function listFilesRecursive(directoryPath) {
  if (!fs.existsSync(directoryPath)) return [];
  return fs.readdirSync(directoryPath, { withFileTypes: true }).flatMap((entry) => {
    const fullPath = path.join(directoryPath, entry.name);
    return entry.isDirectory() ? listFilesRecursive(fullPath) : [fullPath];
  });
}

async function cleanup(options) {
  const runId = requireRunId(options);
  const state = readState(runId);
  const stopped = {
    v2Pid: (await stopRecordedPid(state.v2Pid)) ? state.v2Pid : null,
  };
  fs.rmSync(state.runtimeDirectory, { recursive: true, force: true });
  return {
    runId,
    stopped,
    removedRuntimeDirectory: state.runtimeDirectory,
    preservedEvidenceDirectory: state.evidenceDirectory,
    preservedEvidenceFiles: listFilesRecursive(state.evidenceDirectory),
  };
}

module.exports = { cleanup, launch };
