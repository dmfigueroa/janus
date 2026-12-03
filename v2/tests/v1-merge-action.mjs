import Database from "better-sqlite3";
import { drizzle } from "drizzle-orm/better-sqlite3";
import * as schema from "../../src/db/Schema.ts";
import { setTestDb } from "../../src/db/Db.server.ts";
import { mergeWatchlistsMutation } from "../../src/features/watchlists/merge/Mutation.server.ts";

const database = new Database(process.argv[2]);
setTestDb(drizzle(database, { schema }));

const insertWatchlist = database.prepare(
  "INSERT INTO watchlists (name, item_order_mode, paused_at, last_watched_at) VALUES (?, 'release', ?, ?)",
);
const target = Number(
  insertWatchlist.run("V1 Merge Target", "1999-01-01 00:00:00", "1998-01-01 00:00:00.000")
    .lastInsertRowid,
);
const source = Number(insertWatchlist.run("V1 Merge Source", null, null).lastInsertRowid);
const insertItem = database.prepare(
  "INSERT INTO watchlist_items (watchlist_id, tmdb_id, media_type, title, is_watched, added_at) VALUES (?, ?, 'movie', ?, ?, ?)",
);
insertItem.run(target, "v1-shared", "Target copy", 0, "2019-01-01 00:00:00");
insertItem.run(source, "v1-shared", "Source copy", 1, "2019-06-01 00:00:00");
insertItem.run(source, "v1-only", "Only from v1", 0, "2019-07-01 00:00:00");

const result = await mergeWatchlistsMutation({
  sourceWatchlistIds: [source, source],
  target: { kind: "existing", watchlistId: target },
});
if (!result.success) throw new Error(`${result.code}: ${result.message}`);
database.close();
