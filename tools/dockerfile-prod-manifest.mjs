#!/usr/bin/env node
/**
 * Build the minimal runtime package.json used by Dockerfile's prod-deps stage.
 *
 * The Vite/Nitro build already bundles application code. The runner only needs
 * native / unbundled packages imported by the compiled migrate/seed/server
 * scripts: better-sqlite3 and drizzle-orm. Versions are taken from
 * pnpm-lock.yaml so the install stays pinned to the same resolution as the
 * full lockfile without shipping the entire production dependency tree.
 *
 * Usage (from /app in the image, with package.json and pnpm-lock.yaml present):
 *   node tools/dockerfile-prod-manifest.mjs
 */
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
