#!/usr/bin/env bash
# Microbench for issue #381: summary window work and custom reorder writes.
# Usage: bash tools/bench-v2-watchlist-sql.sh [label]
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
LABEL="${1:-baseline}"
OUT_DIR="${PERF_OUT_DIR:-/opt/cursor/artifacts/perf-381}"
mkdir -p "$OUT_DIR"
OUT_FILE="$OUT_DIR/${LABEL}.log"

echo "load=$(uptime)" | tee "$OUT_FILE"
echo "cores=$(nproc)" | tee -a "$OUT_FILE"
echo "label=$LABEL" | tee -a "$OUT_FILE"
echo "head=$(git -C "$ROOT" rev-parse --short HEAD)" | tee -a "$OUT_FILE"

export PERF_LABEL="$LABEL"
export JANUS_TEST_NODE="${JANUS_TEST_NODE:-$ROOT/tools/pinned-node.sh node -p process.execPath}"
# Resolve JANUS_TEST_NODE to an actual node binary path when using the wrapper form.
if [[ "$JANUS_TEST_NODE" == *"pinned-node.sh"* ]]; then
  JANUS_TEST_NODE="$(bash "$ROOT/tools/pinned-node.sh" node -p 'process.execPath')"
  export JANUS_TEST_NODE
fi

(
  cd "$ROOT"
  bash tools/pinned-node.sh cargo test \
    --manifest-path v2/Cargo.toml \
    --locked \
    --release \
    --test perf_watchlist_sql \
    -- --ignored --nocapture bench_summary_and_reorder
) 2>&1 | tee -a "$OUT_FILE"

echo "wrote $OUT_FILE"
