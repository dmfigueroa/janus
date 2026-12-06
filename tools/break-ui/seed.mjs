import fs from "node:fs";
import path from "node:path";
import Database from "better-sqlite3";
import { demoDataset, emptyDataset, hugeDataset, oneDataset } from "./datasets.mjs";
import { worstDataset } from "./worst-dataset.mjs";

export const DATASET_NAMES = ["demo", "worst", "empty", "one", "huge"];

function loadDataset(name, assetOrigin) {
  switch (name) {
    case "demo":
      return demoDataset(assetOrigin);
    case "worst":
      return worstDataset(assetOrigin);
    case "empty":
      return emptyDataset();
    case "one":
      return oneDataset(assetOrigin);
    case "huge":
      return hugeDataset(assetOrigin);
    default:
      throw new Error(`Unknown dataset: ${name}`);
  }
}

export function seedDatabase({ dbPath, baselineSqlPath, datasetName, assetOrigin }) {
  fs.mkdirSync(path.dirname(dbPath), { recursive: true });
  for (const suffix of ["", "-wal", "-shm"]) {
    const candidate = `${dbPath}${suffix}`;
    if (fs.existsSync(candidate)) {
      fs.unlinkSync(candidate);
    }
  }

  const sqlite = new Database(dbPath);
  try {
    sqlite.pragma("foreign_keys = ON");
    sqlite.exec(fs.readFileSync(baselineSqlPath, "utf8"));
    const dataset = loadDataset(datasetName, assetOrigin);

    const insertWatchlist = sqlite.prepare(`
      INSERT INTO watchlists (name, description, item_order_mode, paused_at, created_at, updated_at, last_watched_at)
      VALUES (?, ?, ?, ?, ?, ?, ?)
    `);
    const insertItem = sqlite.prepare(`
      INSERT INTO watchlist_items (
        watchlist_id, tmdb_id, source, media_type, title,
        parent_id, parent_title, season, episode,
        poster_path, release_date, vote_average, runtime,
        custom_rank, is_watched, authors
      ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
    `);
    const insertLineup = sqlite.prepare(`
      INSERT INTO lineups (kind, system_key, name, enabled, rank)
      VALUES ('custom', NULL, ?, 1, ?)
    `);
    const insertMember = sqlite.prepare(`
      INSERT INTO lineup_watchlists (lineup_id, watchlist_id)
      VALUES (?, ?)
    `);

    const seedTransaction = sqlite.transaction(() => {
      const watchlistIds = dataset.watchlists.map((watchlist, index) => {
        const minute = String(index % 60).padStart(2, "0");
        const timestamp = `2026-01-01 00:${minute}:00`;
        const result = insertWatchlist.run(
          watchlist.name,
          watchlist.description ?? null,
          watchlist.itemOrderMode ?? "release",
          watchlist.pausedAt ?? null,
          timestamp,
          timestamp,
          timestamp,
        );
        const watchlistId = Number(result.lastInsertRowid);
        for (const entry of watchlist.items) {
          insertItem.run(
            watchlistId,
            entry.tmdbId,
            entry.source,
            entry.mediaType,
            entry.title,
            entry.parentId,
            entry.parentTitle,
            entry.season,
            entry.episode,
            entry.posterPath,
            entry.releaseDate,
            entry.voteAverage,
            entry.runtime,
            watchlist.itemOrderMode === "custom" ? entry.customRank : null,
            entry.isWatched ? 1 : 0,
            entry.authors ? JSON.stringify(entry.authors) : null,
          );
        }
        return watchlistId;
      });

      dataset.lineups.forEach((lineup, index) => {
        const result = insertLineup.run(lineup.name, 100 + index);
        const lineupId = Number(result.lastInsertRowid);
        for (const watchlistIndex of lineup.watchlistIndexes) {
          const watchlistId = watchlistIds[watchlistIndex];
          if (watchlistId) {
            insertMember.run(lineupId, watchlistId);
          }
        }
      });
    });

    seedTransaction();
  } finally {
    sqlite.close();
  }
}
