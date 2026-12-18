#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
tag="${1:-janus:docker-rebuild-timing}"
marker="src/redirects.rs"
cd "$root"

docker build --progress=plain -f Dockerfile -t "$tag" .

printf '\n// docker-rebuild-timing %s\n' "$(date +%s)" >> "$marker"
cleanup() {
  git checkout -- "$marker"
}
trap cleanup EXIT

/usr/bin/time -f 'elapsed_s=%e' docker build --progress=plain -f Dockerfile -t "$tag" .
