const { demoWatchlists } = require("./demo-data.cjs");

function seedDemo(database) {
  const insertWatchlist = database.prepare(
    "INSERT INTO watchlists(name,description,item_order_mode) VALUES(?,?,?)",
  );
  const insertItem = database.prepare(
    "INSERT INTO watchlist_items(watchlist_id,tmdb_id,source,media_type,title,release_date,vote_average,runtime,custom_rank,is_watched,authors) VALUES(?,?,?,?,?,?,?,?,?,?,?)",
  );
  database.transaction(() => {
    demoWatchlists.forEach((list) => {
      const { lastInsertRowid } = insertWatchlist.run(
        list.name,
        list.description,
        list.itemOrderMode,
      );
      list.items.forEach((item) => {
        insertItem.run(
          lastInsertRowid,
          item.tmdbId,
          item.source || "tmdb",
          item.mediaType,
          item.title,
          item.releaseDate ?? null,
          item.voteAverage ?? null,
          item.runtime ?? null,
          item.customRank ?? null,
          Number(Boolean(item.isWatched)),
          item.authors ? JSON.stringify(item.authors) : null,
        );
      });
    });
  })();
}

module.exports = { seedDemo };
