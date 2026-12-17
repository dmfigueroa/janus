#!/usr/bin/env bash
# Measure POST /watchlists/{id}/rotate (action=watched) HTMX latency.
# Usage: tools/bench-watch-now-rotate.sh <base-url> <db-path> <out-file> [item-id] [watchlist-id]
set -euo pipefail

base_url=${1:?base url}
db_path=${2:?sqlite path}
out_file=${3:?output path}
item_id=${4:-7}
watchlist_id=${5:-1}
runs=${RUNS:-9}

reset_item() {
  sqlite3 "$db_path" \
    "UPDATE watchlist_items SET is_watched=0 WHERE id=${item_id};
     UPDATE watchlists SET last_watched_at=NULL WHERE id=${watchlist_id};"
}

# ms= is wall time including curl process startup; curl_total= is curl's own
# request time in seconds, without that startup.
measure() {
  local label=$1
  shift
  reset_item
  local start end code total
  start=$(date +%s%N)
  read -r code total < <(curl -sS -o /tmp/janus-rotate-bench.body -w '%{http_code} %{time_total}\n' "$@")
  end=$(date +%s%N)
  local ms=$(((end - start) / 1000000))
  local bytes
  bytes=$(wc -c </tmp/janus-rotate-bench.body)
  printf '%s ms=%s code=%s bytes=%s curl_total=%s\n' "$label" "$ms" "$code" "$bytes" "$total"
}

{
  echo "# claim: Watch Now HTMX mark-watched rotate p50 latency"
  echo "# base=${base_url} db=${db_path} item=${item_id} watchlist=${watchlist_id} runs=${runs}"
  echo "# host_load=$(uptime | sed 's/.*load average: //') nproc=$(nproc)"
  echo "# watchlists=$(sqlite3 "$db_path" 'SELECT COUNT(*) FROM watchlists;') items=$(sqlite3 "$db_path" 'SELECT COUNT(*) FROM watchlist_items;')"
  echo "# warmup"
  measure htmx \
    -X POST "${base_url}/watchlists/${watchlist_id}/rotate" \
    -H 'HX-Request: true' \
    -H "HX-Current-URL: ${base_url}/?lineup=system-movie" \
    -H 'Content-Type: application/x-www-form-urlencoded' \
    --data "surface=watch-now&itemId=${item_id}&action=watched" >/dev/null || true
  echo "# htmx"
  for _ in $(seq 1 "$runs"); do
    measure htmx \
      -X POST "${base_url}/watchlists/${watchlist_id}/rotate" \
      -H 'HX-Request: true' \
      -H "HX-Current-URL: ${base_url}/?lineup=system-movie" \
      -H 'Content-Type: application/x-www-form-urlencoded' \
      --data "surface=watch-now&itemId=${item_id}&action=watched"
  done
  echo "# json"
  for _ in $(seq 1 5); do
    measure json \
      -X POST "${base_url}/watchlists/${watchlist_id}/rotate" \
      -H 'Accept: application/json' \
      -H 'Content-Type: application/json' \
      --data "{\"surface\":\"watch-now\",\"itemId\":${item_id},\"action\":\"watched\"}"
  done
} | tee "$out_file"

mapfile -t times < <(awk '/^htmx ms=/{sub(/.*ms=/,""); sub(/ .*/,""); print}' "$out_file" | sort -n)
count=${#times[@]}
if ((count > 0)); then
  mid=$((count / 2))
  if ((count % 2 == 0)); then
    p50=$(((times[mid - 1] + times[mid]) / 2))
  else
    p50=${times[mid]}
  fi
  echo "# htmx_p50_ms=${p50} range=${times[0]}..${times[count - 1]} n=${count}" | tee -a "$out_file"
  mapfile -t totals < <(awk '/^htmx ms=/{sub(/.*curl_total=/,""); printf "%.1f\n", $1 * 1000}' "$out_file" | sort -n)
  if ((count % 2 == 0)); then
    total_p50=$(awk -v low="${totals[mid - 1]}" -v high="${totals[mid]}" 'BEGIN{printf "%.1f", (low + high) / 2}')
  else
    total_p50=${totals[mid]}
  fi
  echo "# htmx_curl_total_p50_ms=${total_p50} range=${totals[0]}..${totals[count - 1]} n=${count}" | tee -a "$out_file"
fi
