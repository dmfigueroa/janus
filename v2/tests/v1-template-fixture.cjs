// Shared seed + DELETE-mode template publish for OnceLock copies in Rust tests.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

function ensureBaselineSchema(database) {
  const hasWatchlists = database
    .prepare("SELECT 1 AS ok FROM sqlite_master WHERE type = 'table' AND name = 'watchlists'")
    .get();
  if (hasWatchlists) {
    return;
  }
  const baselineSql = fs.readFileSync(path.join(__dirname, "../src/database/baseline.sql"), "utf8");
  database.exec(baselineSql);
}

function seedBaseline(database) {
  database
    .prepare(
      "INSERT INTO watchlists(id,name,description,item_order_mode) VALUES(41, ?, ?, 'custom')",
    )
    .run("Café 東京 <collection>", "Existing v1 collection");
  database
    .prepare(
      "UPDATE watchlists SET created_at = '2020-01-01 12:30:00', updated_at = '2020-01-01T12:30:00.000Z' WHERE id = 41",
    )
    .run();
  database.prepare("INSERT INTO watchlists(id,name) VALUES(42, 'ΟΣ')").run();
  const insert = database.prepare(
    "INSERT INTO watchlist_items(id,watchlist_id,tmdb_id,source,media_type,title,parent_id,parent_title,episode,custom_rank,is_watched,authors,release_date,poster_path) VALUES(?,41,?,?,?,?,?,?,?,?,?,?,?,?)",
  );
  insert.run(
    101,
    "ep-1",
    "tmdb",
    "episode",
    "Opening <script>",
    "show-1",
    "A Show",
    "1",
    2,
    0,
    JSON.stringify(["Écrivain", "著者"]),
    "2020-01-02",
    null,
  );
  insert.run(
    102,
    "ep-2",
    "tmdb",
    "episode",
    "Second",
    "show-1",
    "A Show",
    "2",
    1,
    1,
    null,
    "2020-02-02",
    "/poster.jpg",
  );
  insert.run(
    103,
    "book-1",
    "google_books",
    "book",
    "Last",
    null,
    null,
    null,
    null,
    0,
    "[]",
    null,
    "https://images.example/poster.jpg",
  );
}

function publishTemplate(database) {
  ensureBaselineSchema(database);
  seedBaseline(database);
  database.pragma("wal_checkpoint(TRUNCATE)");
  const mode = database.pragma("journal_mode = DELETE", { simple: true });
  assert.equal(mode, "delete");
}

module.exports = { seedBaseline, publishTemplate };
