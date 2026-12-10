import type Database from "better-sqlite3";
import { count, notInArray, or } from "drizzle-orm";
import { drizzle, type BetterSQLite3Database } from "drizzle-orm/better-sqlite3";
import * as schema from "./Schema.ts";
import {
  checkForeignKeys,
  formatForeignKeyViolations,
  openSqliteConnection,
  type ForeignKeyViolation,
} from "./SqliteConnection.server.ts";

const { lineups, lineupWatchlists, watchlistItems, watchlists } = schema;

type OrphanQueryClient =
  | BetterSQLite3Database<typeof schema>
  | Parameters<Parameters<BetterSQLite3Database<typeof schema>["transaction"]>[0]>[0];

export interface OrphanCounts {
  watchlistItems: number;
  lineupWatchlists: number;
}

export interface OrphanScrubReport {
  databasePath: string;
  mode: "dry-run" | "apply";
  foreignKeyViolationsBefore: ForeignKeyViolation[];
  orphansFound: OrphanCounts;
  deleted: OrphanCounts;
  foreignKeyViolationsAfter: ForeignKeyViolation[];
}

export interface ScrubOrphansOptions {
  apply?: boolean;
}

function orphanWatchlistItemsCondition(db: OrphanQueryClient) {
  return notInArray(watchlistItems.watchlistId, db.select({ id: watchlists.id }).from(watchlists));
}

function orphanLineupMembershipsCondition(db: OrphanQueryClient) {
  return or(
    notInArray(lineupWatchlists.lineupId, db.select({ id: lineups.id }).from(lineups)),
    notInArray(lineupWatchlists.watchlistId, db.select({ id: watchlists.id }).from(watchlists)),
  );
}

function countOrphans(sqlite: Database.Database): OrphanCounts {
  const db = drizzle(sqlite, { schema });
  const orphanedItems =
    db
      .select({ count: count() })
      .from(watchlistItems)
      .where(orphanWatchlistItemsCondition(db))
      .get()?.count ?? 0;
  const orphanedMemberships =
    db
      .select({ count: count() })
      .from(lineupWatchlists)
      .where(orphanLineupMembershipsCondition(db))
      .get()?.count ?? 0;
  return { watchlistItems: orphanedItems, lineupWatchlists: orphanedMemberships };
}

function deleteOrphans(sqlite: Database.Database): OrphanCounts {
  const db = drizzle(sqlite, { schema });
  return db.transaction(
    (transaction) => {
      const removedItems = transaction
        .delete(watchlistItems)
        .where(orphanWatchlistItemsCondition(transaction))
        .run().changes;
      const removedMemberships = transaction
        .delete(lineupWatchlists)
        .where(orphanLineupMembershipsCondition(transaction))
        .run().changes;
      return { watchlistItems: removedItems, lineupWatchlists: removedMemberships };
    },
    { behavior: "immediate" },
  );
}

function dryRunOrphanScrub(sqlite: Database.Database, databasePath: string): OrphanScrubReport {
  const foreignKeyViolationsBefore = checkForeignKeys(sqlite);
  const orphansFound = countOrphans(sqlite);
  return {
    databasePath,
    mode: "dry-run",
    foreignKeyViolationsBefore,
    orphansFound,
    deleted: { watchlistItems: 0, lineupWatchlists: 0 },
    foreignKeyViolationsAfter: foreignKeyViolationsBefore,
  };
}

function applyOrphanScrub(sqlite: Database.Database, databasePath: string): OrphanScrubReport {
  const foreignKeyViolationsBefore = checkForeignKeys(sqlite);
  const orphansFound = countOrphans(sqlite);
  const deleted = deleteOrphans(sqlite);
  const foreignKeyViolationsAfter = checkForeignKeys(sqlite);
  if (foreignKeyViolationsAfter.length > 0) {
    throw new Error(formatForeignKeyViolations(foreignKeyViolationsAfter));
  }
  return {
    databasePath,
    mode: "apply",
    foreignKeyViolationsBefore,
    orphansFound,
    deleted,
    foreignKeyViolationsAfter,
  };
}

export function scrubSqliteOrphans(
  databasePath: string,
  options: ScrubOrphansOptions = {},
): OrphanScrubReport {
  const apply = Boolean(options.apply);
  const sqlite = openSqliteConnection(databasePath, {
    readonly: !apply,
    fileMustExist: true,
  });

  try {
    return apply ? applyOrphanScrub(sqlite, databasePath) : dryRunOrphanScrub(sqlite, databasePath);
  } finally {
    sqlite.close();
  }
}
