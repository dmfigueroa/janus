import { Client } from "@modelcontextprotocol/sdk/client/index.js";
import { StreamableHTTPClientTransport } from "@modelcontextprotocol/sdk/client/streamableHttp.js";
import { afterAll, afterEach, beforeAll, vi } from "vitest";
import { resetTestDb, setTestDb, type AppDatabase } from "@/db/Db.server";
import { watchlists } from "@/db/Schema";
import { createIsolatedTestDb } from "@test/IsolatedDb";
import { restoreServerLogs } from "@test/support/LogCapture";

export type McpHarness = {
  client: Client;
  database: typeof import("@/db/Db.server");
};

type IsolatedMcpDatabase = Awaited<ReturnType<typeof createIsolatedTestDb>>;
type EnvSnapshot = Record<string, string | undefined>;

export function installMcpHarness(): McpHarness {
  const harness = {} as McpHarness;
  let isolated: IsolatedMcpDatabase | undefined;
  let envSnapshot: EnvSnapshot | undefined;

  beforeAll(async () => {
    envSnapshot = snapshotProcessEnv();
    isolated = await openMcpDatabase();
    await seedMcpWatchlists(isolated.db);
    const started = await openMcpClient();
    harness.database = started.database;
    harness.client = started.client;
  });

  afterEach(() => {
    restoreMcpHarnessEffects(envSnapshot);
  });

  afterAll(async () => {
    await closeMcpHarness(harness.client, isolated);
  });

  return harness;
}

function snapshotProcessEnv(): EnvSnapshot {
  return { ...process.env };
}

async function openMcpDatabase() {
  const isolated = await createIsolatedTestDb();
  setTestDb(isolated.db);
  return isolated;
}

async function seedMcpWatchlists(database: AppDatabase) {
  await database.insert(watchlists).values([
    { name: "Recently Added", description: "New arrivals" },
    { name: "Classics", description: "Worth revisiting" },
  ]);
}

async function openMcpClient() {
  const database = await import("@/db/Db.server");
  const client = await connectMcpClient();
  return { database, client };
}

async function connectMcpClient() {
  const { mcpPostHandler } = await import("@/routes/mcp");
  const client = new Client({ name: "janus-test-client", version: "1.0.0" });
  const transport = new StreamableHTTPClientTransport(new URL("http://janus.test/mcp"), {
    requestInit: { headers: { "x-request-id": "mcp-test-request" } },
    fetch: (input, init) => mcpPostHandler({ request: new Request(input, init) }),
  });
  await client.connect(transport);
  return client;
}

function restoreMcpHarnessEffects(envSnapshot: EnvSnapshot | undefined) {
  restoreServerLogs();
  vi.unstubAllEnvs();
  restoreCapturedEnv(envSnapshot);
  vi.restoreAllMocks();
}

function restoreCapturedEnv(envSnapshot: EnvSnapshot | undefined) {
  if (!envSnapshot) {
    return;
  }
  restoreProcessEnv(envSnapshot);
}

function restoreProcessEnv(snapshot: EnvSnapshot) {
  removeEnvKeysAbsentFrom(snapshot);
  applyEnvSnapshot(snapshot);
}

function removeEnvKeysAbsentFrom(snapshot: EnvSnapshot) {
  for (const key of Object.keys(process.env)) {
    deleteEnvKeyIfAbsent(snapshot, key);
  }
}

function deleteEnvKeyIfAbsent(snapshot: EnvSnapshot, key: string) {
  if (snapshot[key] === undefined) {
    delete process.env[key];
  }
}

function applyEnvSnapshot(snapshot: EnvSnapshot) {
  for (const [key, value] of Object.entries(snapshot)) {
    assignEnvValue(key, value);
  }
}

function assignEnvValue(key: string, value: string | undefined) {
  if (value === undefined) {
    delete process.env[key];
    return;
  }
  process.env[key] = value;
}

async function closeMcpHarness(
  client: Client | undefined,
  isolated: IsolatedMcpDatabase | undefined,
) {
  try {
    await closeClient(client);
  } finally {
    resetTestDb();
    closeIsolatedDatabase(isolated);
  }
}

async function closeClient(client: Client | undefined) {
  if (!client) {
    return;
  }
  await client.close();
}

function closeIsolatedDatabase(isolated: IsolatedMcpDatabase | undefined) {
  if (!isolated) {
    return;
  }
  isolated.close();
}
