#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

release=0
for argument in "$@"; do
  case "$argument" in
    --release)
      release=1
      ;;
    -h | --help)
      printf 'Usage: %s [--release]\n' "$(basename "$0")" >&2
      printf 'Starts local v1 (Vite) and v2 (Rust) against a shared SQLite database.\n' >&2
      printf 'Rust builds in debug by default; pass --release for a release binary.\n' >&2
      exit 0
      ;;
    *)
      printf 'Unknown argument: %s\n' "$argument" >&2
      printf 'Usage: %s [--release]\n' "$(basename "$0")" >&2
      exit 1
      ;;
  esac
done

if [ ! -d node_modules/drizzle-orm ] || [ ! -d node_modules/.bin ]; then
  printf 'Root dependencies are missing. Run pnpm install from %s.\n' "$root" >&2
  exit 1
fi

database="${DATABASE_URL:-/tmp/janus-preview.sqlite}"
v1_pid=""
v2_pid=""
pinned_node=(bash "$root/tools/pinned-node.sh")

cleanup() {
  [ -n "$v1_pid" ] && kill "$v1_pid" 2>/dev/null || true
  [ -n "$v2_pid" ] && kill "$v2_pid" 2>/dev/null || true
}
trap cleanup EXIT INT TERM

wait_for_url() {
  local name="$1"
  local url="$2"
  local pid="$3"

  for ((attempt = 0; attempt < 120; attempt++)); do
    if curl -fsS "$url" >/dev/null 2>&1; then
      return 0
    fi
    if ! kill -0 "$pid" 2>/dev/null; then
      printf '%s exited before becoming ready at %s.\n' "$name" "$url" >&2
      return 1
    fi
    sleep 1
  done

  printf 'Timed out waiting for %s at %s.\n' "$name" "$url" >&2
  return 1
}

DATABASE_URL="$database" SEED_ON_STARTUP=true "${pinned_node[@]}" pnpm dlx tsx src/db/Migrate.ts
DATABASE_URL="$database" SEED_ON_STARTUP=true "${pinned_node[@]}" pnpm dlx tsx src/db/Seed.ts

cargo_profile_args=(--locked)
v2_bin="$root/v2/target/debug/janus-v2"
if [ "$release" -eq 1 ]; then
  cargo_profile_args+=(--release)
  v2_bin="$root/v2/target/release/janus-v2"
fi

(cd v2 && cargo build "${cargo_profile_args[@]}")
(
  cd v2
  JANUS_V2_BIND=127.0.0.1:3001 DATABASE_URL="$database" "$v2_bin"
) &
v2_pid=$!

DATABASE_URL="$database" "${pinned_node[@]}" pnpm run dev &
v1_pid=$!

wait_for_url "v2" "http://127.0.0.1:3001/v2/health/live" "$v2_pid"
wait_for_url "v1" "http://localhost:3000" "$v1_pid"

printf 'v1: http://localhost:3000\nv2: http://localhost:3001/v2\ndb: %s\npreview ready\n' "$database"
wait
