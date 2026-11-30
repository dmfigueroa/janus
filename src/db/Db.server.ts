import { createServerOnlyFn } from "@tanstack/react-start";
import type { BetterSQLite3Database } from "drizzle-orm/better-sqlite3";
import { drizzle } from "drizzle-orm/better-sqlite3";
import type Database from "better-sqlite3";
import * as schema from "./Schema";
import { openSqliteConnection, runSqliteMigrations } from "./SqliteConnection.server";
import { registerUnicodeCaseFold } from "./UnicodeCaseFold.server";

export type AppDatabase = BetterSQLite3Database<typeof schema> & {
  $client: Database.Database;
};
export type DatabaseTransaction = Parameters<Parameters<AppDatabase["transaction"]>[0]>[0];

let sqlite: Database.Database | undefined;
let db: AppDatabase | undefined;
let testDb: AppDatabase | undefined;
let isSqliteClosed = false;

function databasePath() {
  return process.env.DATABASE_URL || "sqlite.db";
}

function openDefaultDatabase(): AppDatabase {
  const connection = openSqliteConnection(databasePath());
  registerUnicodeCaseFold(connection);
  sqlite = connection;
  isSqliteClosed = false;
  db = drizzle(connection, { schema });
  return db;
}

function ensureDefaultDatabase(): AppDatabase {
  return db ?? openDefaultDatabase();
}

function resolveDatabase(): AppDatabase {
  return testDb ?? ensureDefaultDatabase();
}

/** Replace the active database. Intended for tests. */
export function setTestDb(database: AppDatabase) {
  testDb = database;
}

export function resetTestDb() {
  testDb = undefined;
}

export const getDb = createServerOnlyFn(() => resolveDatabase());

export function migrateDb(migrationsFolder: string) {
  runSqliteMigrations(ensureDefaultDatabase().$client, migrationsFolder);
}

export function closeDb() {
  if (isSqliteClosed || !sqlite) {
    return;
  }

  sqlite.close();
  isSqliteClosed = true;
  sqlite = undefined;
  db = undefined;
}
