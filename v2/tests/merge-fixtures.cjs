const assert = require("node:assert/strict");
const path = require("node:path");
const { spawnSync } = require("node:child_process");

const mergeFixtureActions = (database) => ({
  "check-v2-merge"() {
    const target = database
      .prepare("SELECT * FROM watchlists WHERE name = 'V2 Merge Target'")
      .get();
    assert.ok(target, "v1 can read the watchlist v2 merged into");
    assert.equal(target.paused_at, "2001-01-01 00:00:00");
    assert.equal(target.last_watched_at, "2000-01-01 00:00:00.000");
    assert.equal(
      database.prepare("SELECT id FROM watchlists WHERE name = 'V2 Merge Source'").get(),
      undefined,
    );
    assert.deepEqual(
      database
        .prepare(
          "SELECT tmdb_id, title, is_watched, added_at, authors FROM watchlist_items WHERE watchlist_id = ? ORDER BY tmdb_id",
        )
        .all(target.id),
      [
        {
          tmdb_id: "only-source",
          title: "Only",
          is_watched: 0,
          added_at: "2021-02-02 00:00:00",
          authors: null,
        },
        {
          tmdb_id: "shared",
          title: "Shared",
          is_watched: 1,
          added_at: "2020-01-01 00:00:00",
          authors: '["Ada"]',
        },
      ],
    );
  },
  "v1-merge"() {
    const status = spawnSync(
      process.execPath,
      [
        "--import",
        path.resolve(__dirname, "alias-loader.mjs"),
        path.resolve(__dirname, "v1-merge-action.mjs"),
        process.argv[2],
      ],
      { stdio: "inherit" },
    );
    if (status.status !== 0) {
      throw new Error(`v1 merge action failed: ${status.status}`);
    }
  },
});

module.exports = { mergeFixtureActions };
