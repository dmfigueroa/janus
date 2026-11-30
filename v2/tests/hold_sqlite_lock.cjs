// Holds a SQLite lock for v2 database tests.
// Opens better-sqlite3 directly. openSqliteConnection would set WAL and undo
// the exclusive-lock test, which needs the rollback journal from rollback-journal.
const Database = require("better-sqlite3");

const databasePath = process.argv[2];
const mode = process.argv[3];
const database = new Database(databasePath);
database.pragma("busy_timeout = 0");

if (mode === "exclusive" || mode === "immediate") {
  database.exec(mode === "exclusive" ? "BEGIN EXCLUSIVE" : "BEGIN IMMEDIATE");
  process.stdout.write("locked\n");
  process.stdin.on("end", () => {
    database.exec("ROLLBACK");
    database.close();
    process.exit(0);
  });
  process.stdin.resume();
} else if (mode === "watch-all") {
  database.exec("BEGIN IMMEDIATE");
  database.prepare("UPDATE watchlist_items SET is_watched = 1 WHERE watchlist_id = 41").run();
  process.stdout.write("holding\n");
  process.stdin.once("data", () => {
    database.exec("COMMIT");
    database.close();
    process.stdout.write("committed\n");
    process.exit(0);
  });
  process.stdin.resume();
} else {
  throw new Error(`Unknown lock mode: ${mode}`);
}
