const Database = require("better-sqlite3");

function openSqliteConnection(databasePath, options = {}) {
  const database = new Database(databasePath, { timeout: 5000, ...options });
  database.pragma("busy_timeout = 5000");
  if (!options.readonly && databasePath !== ":memory:" && databasePath !== "") {
    database.pragma("journal_mode = WAL");
  }
  database.pragma(`foreign_keys = ${options.foreignKeys === false ? "OFF" : "ON"}`);
  return database;
}

module.exports = { openSqliteConnection };
