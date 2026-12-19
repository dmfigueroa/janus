const { execFileSync, spawn } = require("node:child_process");
const fs = require("node:fs");
const net = require("node:net");
const os = require("node:os");
const path = require("node:path");
const { openSqliteConnection } = require("./sqlite-fixture.cjs");
const { stopServer } = require("./layout-server.cjs");

const root = path.resolve(__dirname, "..");

function seedManyWatchlists(databasePath, activeCount) {
  execFileSync(process.execPath, [path.join(__dirname, "create_v1_fixture.cjs"), databasePath], {
    cwd: root,
    stdio: "inherit",
  });
  const database = openSqliteConnection(databasePath);
  try {
    const insertList = database.prepare(
      "INSERT INTO watchlists(id,name,item_order_mode,last_watched_at,paused_at) VALUES(?,?,'release',?,?)",
    );
    const insertItem = database.prepare(
      "INSERT INTO watchlist_items(id,watchlist_id,tmdb_id,source,media_type,title,is_watched) VALUES(?,?,?,'tmdb','movie',?,?)",
    );
    database.transaction(() => {
      database.prepare("DELETE FROM watchlist_items").run();
      database.prepare("DELETE FROM watchlists").run();
      for (let index = 1; index <= activeCount; index += 1) {
        const minute = String(Math.floor(index / 60)).padStart(2, "0");
        const second = String(index % 60).padStart(2, "0");
        insertList.run(
          index,
          `Infinite ${String(index).padStart(3, "0")}`,
          `2024-01-01 ${minute}:${second}:00.000`,
          null,
        );
        insertItem.run(index * 10, index, `inf-${index}-1`, `Movie ${index}A`, 0);
        insertItem.run(index * 10 + 1, index, `inf-${index}-2`, `Movie ${index}B`, 0);
      }
      insertList.run(901, "Finished List", "2024-01-01 00:00:00.000", null);
      insertItem.run(9010, 901, "done-1", "Done Movie", 1);
      insertList.run(902, "Empty Shelf", null, null);
      insertList.run(903, "Paused List", "2024-01-01 00:00:00.000", "2025-01-01T00:00:00.000Z");
      insertItem.run(9030, 903, "paused-1", "Paused Movie", 0);
    })();
  } finally {
    database.close();
  }
}

async function waitForReady(baseURL, child) {
  const deadline = Date.now() + 30_000;
  while (Date.now() < deadline) {
    try {
      if ((await fetch(`${baseURL}/health/live`)).ok) return;
    } catch {
      // retry until ready
    }
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  await stopServer(child);
  throw new Error("Timed out starting janus-v2");
}

async function startInfiniteServer(activeCount = 120) {
  const temporaryDirectory = fs.mkdtempSync(path.join(os.tmpdir(), "janus-browse-scroll-"));
  const databasePath = path.join(temporaryDirectory, "v1.sqlite");
  seedManyWatchlists(databasePath, activeCount);
  const lockPath = path.join(root, "target", ".janus-v2-build.lock");
  fs.mkdirSync(path.dirname(lockPath), { recursive: true });
  execFileSync("flock", ["-x", lockPath, process.env.CARGO ?? "cargo", "build", "--locked"], {
    cwd: root,
    stdio: "inherit",
  });
  const probe = net.createServer();
  await new Promise((resolve) => probe.listen(0, "127.0.0.1", resolve));
  const { port } = probe.address();
  await new Promise((resolve) => probe.close(resolve));
  const baseURL = `http://127.0.0.1:${port}`;
  const child = spawn(path.join(root, "target", "debug", "janus-v2"), {
    cwd: root,
    env: { ...process.env, DATABASE_URL: databasePath, JANUS_V2_BIND: `127.0.0.1:${port}` },
    stdio: ["ignore", "pipe", "pipe"],
  });
  await waitForReady(baseURL, child);
  return { baseURL, child, temporaryDirectory };
}

module.exports = { startInfiniteServer };
