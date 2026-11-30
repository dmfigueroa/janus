import * as schema from "@/db/Schema";
import type { AppDatabase } from "@/db/Db.server";

/** Clear watchlist rows so each test starts from an empty catalog. */
export async function clearTestDb(database: AppDatabase) {
  await database.delete(schema.watchlistItems);
  await database.delete(schema.watchlists);
}
