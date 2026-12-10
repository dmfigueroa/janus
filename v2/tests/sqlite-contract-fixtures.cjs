function sqliteContractActions(database) {
  return {
    "rollback-journal"() {
      database.pragma("journal_mode = DELETE");
    },
    "v1-cascading-deletes"() {
      database
        .prepare("INSERT INTO lineups(id, kind, name, rank) VALUES(10, 'custom', 'Weekend', 0)")
        .run();
      database
        .prepare("INSERT INTO lineup_watchlists(lineup_id, watchlist_id) VALUES(10, 41)")
        .run();
      database
        .prepare("INSERT INTO lineup_watchlists(lineup_id, watchlist_id) VALUES(10, 42)")
        .run();
      database.prepare("DELETE FROM watchlists WHERE id = 41").run();
      database.prepare("DELETE FROM lineups WHERE id = 10").run();
    },
  };
}

module.exports = { sqliteContractActions };
