import { getDb, type DatabaseTransaction } from "@/db/Db.server";
import { lineups } from "@/db/Schema";
import type { SystemLineupKey } from "@/features/lineups/LineupReference";

type Database = ReturnType<typeof getDb>;

const defaults = [
  ["movie", "Movies"],
  ["television", "TV"],
  ["game", "Games"],
  ["book", "Books"],
  ["comic", "Comics"],
] as const satisfies ReadonlyArray<readonly [SystemLineupKey, string]>;

export function initializeLineups(transaction: DatabaseTransaction) {
  defaults.forEach(([key, name], rank) => {
    transaction
      .insert(lineups)
      .values({ kind: "system", systemKey: key, name, rank })
      .onConflictDoNothing({ target: lineups.systemKey })
      .run();
  });
}

export function ensureSystemLineupsSeeded(db: Database) {
  if (systemDefaultsPresent(db)) {
    return;
  }
  db.transaction((transaction) => {
    initializeLineups(transaction);
  });
}

function systemDefaultsPresent(connection: Database | DatabaseTransaction) {
  const systemKeys = new Set(
    connection
      .select({ systemKey: lineups.systemKey })
      .from(lineups)
      .all()
      .map((row) => row.systemKey)
      .filter((key): key is SystemLineupKey => key !== null),
  );
  return defaults.every(([key]) => systemKeys.has(key));
}
