// Run with the supported Node ABI; production migrations own this fixture schema.
const assert = require("node:assert/strict");
const path = require("node:path");
const {
  openSqliteConnection,
  runSqliteMigrations,
} = require("../../src/db/SqliteConnection.server.ts");
const { bulkWatchlists } = require("./bulk-watchlists.cjs");
const {
  releaseTieBreaks,
  addUnrankedInRelease,
  checkOrderModeV1Read,
} = require("./order-mode-fixtures.cjs");
const { rejectItemTitle, editItemFromV1, checkV2EditedItems } = require("./item-edit-fixtures.cjs");
const { sqliteContractActions } = require("./sqlite-contract-fixtures.cjs");
const { seedBaseline, publishTemplate } = require("./v1-template-fixture.cjs");
const { mergeFixtureActions } = require("./merge-fixtures.cjs");
const database = openSqliteConnection(process.argv[2]);
const customOrder = "ORDER BY custom_rank IS NULL, custom_rank, id";
const watchlistItemIds = (watchlistId) =>
  database
    .prepare(`SELECT id FROM watchlist_items WHERE watchlist_id=? ${customOrder}`)
    .all(watchlistId)
    .map((row) => row.id);
const watchlistItemRanks = (watchlistId) =>
  database
    .prepare(`SELECT id, custom_rank FROM watchlist_items WHERE watchlist_id=? ${customOrder}`)
    .all(watchlistId);

const actions = {
  "check-reorder"() {
    assert.deepEqual(watchlistItemIds(41), [101, 103, 102]);
    database.prepare("UPDATE watchlist_items SET custom_rank=0 WHERE id=102").run();
  },
  "reject-rank"() {
    database.exec(
      "CREATE TRIGGER reject_rank BEFORE UPDATE OF custom_rank ON watchlist_items WHEN NEW.id=102 BEGIN SELECT RAISE(ABORT, 'test failure'); END",
    );
  },
  "reject-item-title"() {
    rejectItemTitle(database);
  },
  "v1-edit-item"() {
    editItemFromV1(database);
  },
  "check-v2-edited-items"() {
    checkV2EditedItems(database);
  },
  gapped() {
    database
      .prepare("INSERT INTO watchlists(id,name,item_order_mode) VALUES(43, 'Gapped', 'custom')")
      .run();
    const insert = database.prepare(
      "INSERT INTO watchlist_items(id,watchlist_id,tmdb_id,source,media_type,title,custom_rank,release_date) VALUES(?,43,?,'tmdb','movie',?,?,?)",
    );
    [
      [201, "g-1", "First", 1, "2020-01-01"],
      [202, "g-2", "Second", 10, "2020-02-01"],
      [203, "g-3", "Third", 11, "2020-03-01"],
      [204, "g-4", "Fourth", 12, "2020-04-01"],
    ].forEach(([id, tmdbId, title, rank, releaseDate]) =>
      insert.run(id, tmdbId, title, rank, releaseDate),
    );
  },
  "check-gapped-reorder"() {
    assert.deepEqual(watchlistItemRanks(43), [
      { id: 201, custom_rank: 1 },
      { id: 202, custom_rank: 2 },
      { id: 204, custom_rank: 3 },
      { id: 203, custom_rank: 4 },
    ]);
  },
  release() {
    database.prepare("UPDATE watchlists SET item_order_mode = 'release' WHERE id = 41").run();
  },
  "release-no-ranks"() {
    database.prepare("UPDATE watchlists SET item_order_mode = 'release' WHERE id = 41").run();
    database.prepare("UPDATE watchlist_items SET custom_rank = NULL WHERE watchlist_id = 41").run();
  },
  "release-tie-breaks"() {
    releaseTieBreaks(database);
  },
  "add-unranked-in-release"() {
    addUnrankedInRelease(database);
  },
  "check-order-mode-v1-read"() {
    checkOrderModeV1Read(database);
  },
  mutate() {
    database.prepare("UPDATE watchlist_items SET is_watched = 1 WHERE id = 101").run();
  },
  "watch-all"() {
    database.prepare("UPDATE watchlist_items SET is_watched = 1 WHERE watchlist_id = 41").run();
  },
  "check-web-created"() {
    const row = database.prepare("SELECT * FROM watchlists WHERE name = 'From v2'").get();
    assert.ok(row, "v2-created watchlist is readable after reopening through v1 tooling");
    assert.equal(row.description, "");
    assert.equal(row.item_order_mode, "release");
    assert.equal(row.paused_at, null);
    assert.match(row.updated_at, /^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}$/);
    assert.match(row.created_at, /^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}$/);
    assert.match(row.last_watched_at, /^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}\.\d{3}$/);
    const htmx = database.prepare("SELECT * FROM watchlists WHERE name = 'HTMX created'").get();
    assert.ok(htmx, "HTMX-created watchlist is readable after reopening through v1 tooling");
    assert.equal(htmx.description, "");
    assert.equal(htmx.item_order_mode, "custom");
  },
  "check-mcp-created"() {
    const row = database.prepare("SELECT * FROM watchlists WHERE name = 'MCP created'").get();
    assert.ok(row, "MCP-created watchlist is readable after reopening through v1 tooling");
    assert.equal(row.description, null);
    assert.equal(row.item_order_mode, "release");
    assert.equal(row.paused_at, null);
    assert.ok(row.updated_at, "MCP update must set the Drizzle-compatible updated timestamp");
  },
  many() {
    const insert = database.prepare("INSERT INTO watchlists(name) VALUES(?)");
    for (let index = 0; index < 60; index += 1) {
      insert.run(`Bulk list ${String(index).padStart(2, "0")}`);
    }
  },
  bulk() {
    bulkWatchlists(database, 30);
  },
  "perf-scale"() {
    const insertWatchlist = database.prepare(
      "INSERT INTO watchlists(name, item_order_mode) VALUES(?, ?)",
    );
    const insertItem = database.prepare(
      "INSERT INTO watchlist_items(id,watchlist_id,tmdb_id,source,media_type,title,custom_rank,release_date,is_watched) VALUES(?,?,?,'tmdb','movie',?,?,?,?)",
    );
    for (let index = 0; index < 100; index += 1) {
      const watchlistId = Number(
        insertWatchlist.run(`Perf release ${String(index).padStart(3, "0")}`, "release")
          .lastInsertRowid,
      );
      for (let itemIndex = 0; itemIndex < 200; itemIndex += 1) {
        insertItem.run(
          watchlistId * 1000 + itemIndex,
          watchlistId,
          `perf-release-${watchlistId}-${itemIndex}`,
          `Perf release item ${itemIndex}`,
          null,
          `2020-${String((itemIndex % 12) + 1).padStart(2, "0")}-01`,
          itemIndex < 100 ? 1 : 0,
        );
      }
    }
    const customId = Number(insertWatchlist.run("Perf custom 500", "custom").lastInsertRowid);
    for (let itemIndex = 0; itemIndex < 500; itemIndex += 1) {
      insertItem.run(
        9_000_000 + itemIndex,
        customId,
        `perf-custom-${itemIndex}`,
        `Perf custom item ${itemIndex}`,
        itemIndex + 1,
        `2021-${String((itemIndex % 12) + 1).padStart(2, "0")}-15`,
        0,
      );
    }
  },
  ...mergeFixtureActions(database),
  incompatible() {
    database.exec("ALTER TABLE watchlists ADD COLUMN unexpected TEXT");
  },
  wal() {
    database.pragma("journal_mode = WAL");
  },
  ...sqliteContractActions(database),
};
const requestedAction = process.argv[3];
if (requestedAction === "publish-template") {
  publishTemplate(database);
  database.close();
  process.exit(0);
}
const action = actions[requestedAction];
if (requestedAction && !action) {
  throw new Error(`Unknown fixture action: ${requestedAction}`);
}
if (action) {
  action();
  database.close();
  process.exit(0);
}
runSqliteMigrations(database, path.resolve(__dirname, "../../drizzle"));
seedBaseline(database);
database.close();
