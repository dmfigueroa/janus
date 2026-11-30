#!/usr/bin/env node
import { readFileSync, writeFileSync } from "node:fs";

const RUNTIME_DEPENDENCIES = ["better-sqlite3", "drizzle-orm"];

function lockfileVersion(lockfileText, packageName) {
  const escapedName = packageName.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const pattern = new RegExp(`^  ${escapedName}@([^:\\s]+):`, "m");
  const match = lockfileText.match(pattern);
  if (!match) {
    throw new Error(`missing ${packageName} in pnpm-lock.yaml`);
  }
  return match[1];
}

const rootPackage = JSON.parse(readFileSync("package.json", "utf8"));
const lockfileText = readFileSync("pnpm-lock.yaml", "utf8");

const dependencies = Object.fromEntries(
  RUNTIME_DEPENDENCIES.map((packageName) => [
    packageName,
    lockfileVersion(lockfileText, packageName),
  ]),
);

const runtimePackage = {
  name: "janus-runtime",
  private: true,
  type: "module",
  packageManager: rootPackage.packageManager,
  dependencies,
  pnpm: {
    onlyBuiltDependencies: ["better-sqlite3"],
  },
};

writeFileSync("package.json", `${JSON.stringify(runtimePackage, null, 2)}\n`);
