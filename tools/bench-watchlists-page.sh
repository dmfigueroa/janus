#!/usr/bin/env bash
set -euo pipefail

# claim: GET /watchlists HTML p50 wall latency on a large fixture
base_url=${1:?base url}
db_path=${2:?sqlite path}
out_file=${3:?output path}
runs=${RUNS:-9}

measure() {
  local label=$1
  shift
  local start end code total
  start=$(date +%s%N)
  read -r code total < <(curl -sS -o /tmp/janus-watchlists-bench.body -w '%{http_code} %{time_total}\n' "$@")
  end=$(date +%s%N)
  local wall_ms=$(((end - start) / 1000000))
  local bytes cards
  bytes=$(wc -c </tmp/janus-watchlists-bench.body)
  cards=$(grep -c 'class="watchlist-card" role="group"' /tmp/janus-watchlists-bench.body || true)
  printf '%s wall_ms=%s code=%s bytes=%s cards=%s curl_total_s=%s\n' "$label" "$wall_ms" "$code" "$bytes" "$cards" "$total"
}

{
  echo "# claim: GET /watchlists HTML p50 wall latency"
  echo "# base=${base_url} db=${db_path} runs=${runs}"
  echo "# host_load=$(uptime | sed 's/.*load average: //') nproc=$(nproc)"
  echo "# watchlists=$(sqlite3 "$db_path" 'SELECT COUNT(*) FROM watchlists;') items=$(sqlite3 "$db_path" 'SELECT COUNT(*) FROM watchlist_items;')"
  echo "# warmup"
  measure page -H 'Accept: text/html' "${base_url}/watchlists" >/dev/null || true
  echo "# page"
  for _ in $(seq 1 "$runs"); do
    measure page -H 'Accept: text/html' "${base_url}/watchlists"
  done
  echo "# json"
  for _ in $(seq 1 5); do
    measure json -H 'Accept: application/json' "${base_url}/watchlists"
  done
} | tee "$out_file"

mapfile -t times < <(awk '/^page wall_ms=/{sub(/.*wall_ms=/,""); sub(/ .*/,""); print}' "$out_file" | sort -n)
count=${#times[@]}
if ((count > 0)); then
  mid=$((count / 2))
  if ((count % 2 == 0)); then
    p50=$(((times[mid - 1] + times[mid]) / 2))
  else
    p50=${times[mid]}
  fi
  echo "# page_wall_p50_ms=${p50} range=${times[0]}..${times[count - 1]} n=${count}" | tee -a "$out_file"
fi
