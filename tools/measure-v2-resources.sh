#!/usr/bin/env bash
# Measure v1 (Vite dev) and v2 (debug binary) on one verify-launched seeded SQLite.
# Prints one JSON document. Cleans up that verify run on exit.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
verify="$root/.agents/skills/verify/scripts/verify-janus"
run_id="issue273-resources"
v1_port="3910"
v2_port="3911"
devtools_port="${TANSTACK_DEVTOOLS_PORT:-42169}"
out=""

usage() {
  printf 'Usage: %s [--run-id ID] [--v1-port PORT] [--v2-port PORT] [--out PATH]\n' "$(basename "$0")" >&2
  printf 'Launches an isolated verify stack, samples RSS and CPU, then cleans it up.\n' >&2
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --run-id)
      run_id="$2"
      shift 2
      ;;
    --v1-port)
      v1_port="$2"
      shift 2
      ;;
    --v2-port)
      v2_port="$2"
      shift 2
      ;;
    --out)
      out="$2"
      shift 2
      ;;
    -h | --help)
      usage
      exit 0
      ;;
    *)
      printf 'Unknown argument: %s\n' "$1" >&2
      usage
      exit 1
      ;;
  esac
done

if [[ ! "$run_id" =~ ^[A-Za-z0-9._-]+$ ]]; then
  printf 'Refusing run id %s\n' "$run_id" >&2
  exit 1
fi

clk_tck="$(getconf CLK_TCK)"
work="$(mktemp -d)"
launch_log="$work/launch.log"
requests="$work/requests.jsonl"
: >"$requests"
cleanup_done=0
owns_stack=0

cleanup_run() {
  if [[ "$cleanup_done" -eq 1 ]]; then
    return
  fi
  cleanup_done=1
  # Only stop a verify stack this invocation launched. A preflight exit must not
  # destroy another measurement that still holds the same run id and ports.
  if [[ "$owns_stack" -eq 1 ]]; then
    "$verify" cleanup --run-id "$run_id" >/dev/null 2>&1 || true
  fi
  rm -rf "$work"
}
trap cleanup_run EXIT

port_busy() {
  timeout 0.3 bash -c "echo >/dev/tcp/127.0.0.1/$1" >/dev/null 2>&1
}

if port_busy "$v1_port" || port_busy "$v2_port" || port_busy "$devtools_port"; then
  printf 'Port %s, %s, or %s is already in use.\n' "$v1_port" "$v2_port" "$devtools_port" >&2
  exit 1
fi

if [[ -f "/tmp/janus-verify-${run_id}/state.json" ]]; then
  "$verify" cleanup --run-id "$run_id" >/dev/null 2>&1 || true
fi

now_s() {
  date +%s.%N
}

pid_field() {
  local pid="$1"
  local field="$2"
  awk -v field="$field" '{
    marker = index($0, ")")
    split(substr($0, marker + 2), parts, " ")
    print parts[field]
  }' "/proc/${pid}/stat"
}

tree_pids() {
  local pid="$1"
  local child
  local children
  printf '%s\n' "$pid"
  children="$(ps -o pid= --ppid "$pid" 2>/dev/null || true)"
  for child in $children; do
    tree_pids "$child"
  done
}

tree_rss_kib() {
  local root_pid="$1"
  local pid rss total=0
  while IFS= read -r pid; do
    [[ -z "$pid" ]] && continue
    rss="$(awk '/^VmRSS:/ {print $2}' "/proc/${pid}/status" 2>/dev/null || true)"
    total=$((total + ${rss:-0}))
  done < <(tree_pids "$root_pid")
  printf '%s\n' "$total"
}

tree_cpu_ticks() {
  local root_pid="$1"
  local pid ticks total=0
  while IFS= read -r pid; do
    [[ -z "$pid" ]] && continue
    [[ -r "/proc/${pid}/stat" ]] || continue
    ticks="$(pid_field "$pid" 12)"
    ticks=$((ticks + $(pid_field "$pid" 13)))
    total=$((total + ticks))
  done < <(tree_pids "$root_pid")
  printf '%s\n' "$total"
}

tree_hwm_kib() {
  local root_pid="$1"
  local pid hwm total=0
  while IFS= read -r pid; do
    [[ -z "$pid" ]] && continue
    hwm="$(awk '/^VmHWM:/ {print $2}' "/proc/${pid}/status" 2>/dev/null || true)"
    total=$((total + ${hwm:-0}))
  done < <(tree_pids "$root_pid")
  printf '%s\n' "$total"
}

process_table() {
  local root_pid="$1"
  local table="$work/procs.jsonl"
  local pid comm rss
  : >"$table"
  while IFS= read -r pid; do
    [[ -z "$pid" ]] && continue
    comm="$(tr -d '\n' <"/proc/${pid}/comm" 2>/dev/null || printf '?')"
    rss="$(awk '/^VmRSS:/ {print $2}' "/proc/${pid}/status" 2>/dev/null || true)"
    jq -nc --argjson pid "$pid" --arg comm "$comm" --argjson rssKib "${rss:-0}" \
      '{pid:$pid,comm:$comm,rssKib:$rssKib}' >>"$table"
  done < <(tree_pids "$root_pid")
  jq -s '.' "$table"
}

find_v2_pid() {
  local pid
  local pids
  pids="$(pgrep -x janus-v2 || true)"
  for pid in $pids; do
    if tr '\0' '\n' <"/proc/${pid}/environ" 2>/dev/null | grep -Fxq "JANUS_V2_BIND=127.0.0.1:${v2_port}"; then
      printf '%s\n' "$pid"
      return 0
    fi
  done
  return 1
}

find_v1_pid() {
  local pid
  local pids
  local args
  # Node names this process MainThread, so match the vite.js argument, not comm.
  pids="$(pgrep -f 'vite\.js' || true)"
  for pid in $pids; do
    args="$(tr '\0' '\n' <"/proc/${pid}/cmdline" 2>/dev/null || true)"
    printf '%s\n' "$args" | grep -Fq 'vite.js' || continue
    printf '%s\n' "$args" | grep -Fxq -- '--port' || continue
    printf '%s\n' "$args" | grep -Fxq -- "$v1_port" || continue
    printf '%s\n' "$pid"
    return 0
  done
  return 1
}

proc_start_s() {
  local pid="$1"
  local ticks btime
  ticks="$(pid_field "$pid" 20)"
  btime="$(awk '/^btime / {print $2}' /proc/stat)"
  awk -v btime="$btime" -v ticks="$ticks" -v clk="$clk_tck" 'BEGIN { printf "%.3f\n", btime + (ticks / clk) }'
}

binary_existed=0
if [[ -x "$root/v2/target/debug/janus-v2" ]]; then
  binary_existed=1
fi
build_start="$(now_s)"
if ! cargo build --manifest-path "$root/v2/Cargo.toml" --locked >"$work/cargo-build.log" 2>&1; then
  cat "$work/cargo-build.log" >&2
  exit 1
fi
build_end="$(now_s)"
build_seconds="$(awk -v a="$build_start" -v b="$build_end" 'BEGIN { printf "%.3f", b - a }')"
binary_bytes="$(stat -c '%s' "$root/v2/target/debug/janus-v2")"

load_before="$(cut -d' ' -f1-3 /proc/loadavg)"
launch_start="$(now_s)"
# The environment Vite already binds TanStack devtools on 42069. A second dev server
# must take a different port or it exits with EADDRINUSE before it can serve.
export TANSTACK_DEVTOOLS_PORT="$devtools_port"
"$verify" launch --run-id "$run_id" --no-build --v1-port "$v1_port" --v2-port "$v2_port" >"$launch_log" 2>&1 &
launch_pid=$!
owns_stack=1
v1_pid=""
v2_pid=""
v1_ready=""
v2_ready=""
v1_ready_status=0
v2_ready_status=0

for attempt in $(seq 1 6000); do
  if [[ -z "$v2_pid" ]]; then
    v2_pid="$(find_v2_pid || true)"
  fi
  if [[ -z "$v1_pid" ]]; then
    v1_pid="$(find_v1_pid || true)"
  fi
  if [[ -n "$v2_pid" && -z "$v2_ready" ]]; then
    v2_body="$work/v2-ready.body"
    v2_code="$(curl -sS -o "$v2_body" -w '%{http_code}' --max-time 2 "http://127.0.0.1:${v2_port}/v2/health/ready" || true)"
    if [[ "$v2_code" == "200" ]] && grep -Fq "Database compatibility validated" "$v2_body"; then
      v2_ready="$(now_s)"
      v2_ready_status=200
    fi
  fi
  if [[ -n "$v1_pid" && -z "$v1_ready" ]]; then
    v1_body="$work/v1-ready.body"
    v1_code="$(curl -sS -o "$v1_body" -w '%{http_code}' --max-time 5 "http://127.0.0.1:${v1_port}/watchlists" || true)"
    if [[ "$v1_code" == "200" ]] && grep -Fq "Marvel Cinematic Universe" "$v1_body"; then
      v1_ready="$(now_s)"
      v1_ready_status=200
    fi
  fi
  if [[ -n "$v1_ready" && -n "$v2_ready" ]]; then
    wait "$launch_pid"
    break
  fi
  if ! kill -0 "$launch_pid" 2>/dev/null; then
    wait "$launch_pid" || true
    break
  fi
  if ((attempt % 100 == 0)); then
    printf 'still waiting for ready, attempt %s, v1_pid=%s v2_pid=%s\n' "$attempt" "${v1_pid:-none}" "${v2_pid:-none}" >&2
  fi
  sleep 0.1
done
launch_end="$(now_s)"

state_file="/tmp/janus-verify-${run_id}/state.json"
if [[ -f "$state_file" ]]; then
  [[ -z "$v1_pid" ]] && v1_pid="$(jq -r '.v1Pid // empty' "$state_file")"
  [[ -z "$v2_pid" ]] && v2_pid="$(jq -r '.v2Pid // empty' "$state_file")"
fi
if [[ -n "$v2_pid" && -z "$v2_ready" ]]; then
  v2_body="$work/v2-ready.body"
  v2_code="$(curl -sS -o "$v2_body" -w '%{http_code}' --max-time 5 "http://127.0.0.1:${v2_port}/v2/health/ready" || true)"
  if [[ "$v2_code" == "200" ]] && grep -Fq "Database compatibility validated" "$v2_body"; then
    v2_ready="$launch_end"
    v2_ready_status=200
  fi
fi
if [[ -n "$v1_pid" && -z "$v1_ready" ]]; then
  v1_body="$work/v1-ready.body"
  v1_code="$(curl -sS -o "$v1_body" -w '%{http_code}' --max-time 20 "http://127.0.0.1:${v1_port}/watchlists" || true)"
  if [[ "$v1_code" == "200" ]] && grep -Fq "Marvel Cinematic Universe" "$v1_body"; then
    v1_ready="$launch_end"
    v1_ready_status=200
  fi
fi

if [[ -z "$v1_ready" || -z "$v2_ready" ]]; then
  kill "$launch_pid" 2>/dev/null || true
  [[ -n "$v1_pid" ]] && kill -- "-${v1_pid}" 2>/dev/null || true
  [[ -n "$v2_pid" ]] && kill -- "-${v2_pid}" 2>/dev/null || true
  printf 'Launch did not become ready. Launch log follows.\n' >&2
  cat "$launch_log" >&2 || true
  printf 'Server logs follow.\n' >&2
  cat "/tmp/janus-verify-${run_id}/v1.log" "/tmp/janus-verify-${run_id}/v2.log" >&2 || true
  exit 1
fi

state_v1="$(jq -r '.v1Pid' "/tmp/janus-verify-${run_id}/state.json")"
state_v2="$(jq -r '.v2Pid' "/tmp/janus-verify-${run_id}/state.json")"
if [[ "$state_v1" != "$v1_pid" || "$state_v2" != "$v2_pid" ]]; then
  printf 'Discovered pids v1=%s v2=%s disagree with state v1=%s v2=%s\n' "$v1_pid" "$v2_pid" "$state_v1" "$state_v2" >&2
  exit 1
fi

v1_start="$(proc_start_s "$v1_pid")"
v2_start="$(proc_start_s "$v2_pid")"
v1_startup="$(awk -v a="$v1_start" -v b="$v1_ready" 'BEGIN { printf "%.3f", b - a }')"
v2_startup="$(awk -v a="$v2_start" -v b="$v2_ready" 'BEGIN { printf "%.3f", b - a }')"
launch_seconds="$(awk -v a="$launch_start" -v b="$launch_end" 'BEGIN { printf "%.3f", b - a }')"
migrate_seconds="$(awk -v a="$launch_start" -v b="$v2_start" 'BEGIN { printf "%.3f", b - a }')"

sleep 1
v1_cpu_idle_a="$(tree_cpu_ticks "$v1_pid")"
v2_cpu_idle_a="$(tree_cpu_ticks "$v2_pid")"
v1_rss_1="$(tree_rss_kib "$v1_pid")"
v2_rss_1="$(tree_rss_kib "$v2_pid")"
sleep 1
v1_idle_procs="$(process_table "$v1_pid")"
v2_idle_procs="$(process_table "$v2_pid")"
v1_rss_2="$(tree_rss_kib "$v1_pid")"
v2_rss_2="$(tree_rss_kib "$v2_pid")"
sleep 1
v1_rss_3="$(tree_rss_kib "$v1_pid")"
v2_rss_3="$(tree_rss_kib "$v2_pid")"
v1_cpu_idle_b="$(tree_cpu_ticks "$v1_pid")"
v2_cpu_idle_b="$(tree_cpu_ticks "$v2_pid")"

median3() {
  printf '%s\n' "$1" "$2" "$3" | sort -n | sed -n '2p'
}

ticks_to_s() {
  awk -v ticks="$1" -v clk="$clk_tck" 'BEGIN { printf "%.3f", ticks / clk }'
}

v1_idle_cpu="$(ticks_to_s $((v1_cpu_idle_b - v1_cpu_idle_a)))"
v2_idle_cpu="$(ticks_to_s $((v2_cpu_idle_b - v2_cpu_idle_a)))"
v1_idle_median="$(median3 "$v1_rss_1" "$v1_rss_2" "$v1_rss_3")"
v2_idle_median="$(median3 "$v2_rss_1" "$v2_rss_2" "$v2_rss_3")"

db_json="$("$verify" db --run-id "$run_id" "SELECT (SELECT COUNT(*) FROM watchlists) AS watchlists, (SELECT COUNT(*) FROM watchlist_items) AS items")"
watchlists="$(jq -r '.rows[0].watchlists' <<<"$db_json")"
items="$(jq -r '.rows[0].items' <<<"$db_json")"
db_path="/tmp/janus-verify-${run_id}/janus.sqlite"
db_bytes="$(stat -c '%s' "$db_path")"
wal_bytes=0
shm_bytes=0
[[ -f "${db_path}-wal" ]] && wal_bytes="$(stat -c '%s' "${db_path}-wal")"
[[ -f "${db_path}-shm" ]] && shm_bytes="$(stat -c '%s' "${db_path}-shm")"

record_request() {
  local side="$1"
  local method="$2"
  local url="$3"
  local marker="$4"
  local body_file="$5"
  local code="$6"
  local bytes marker_found error
  bytes="$(wc -c <"$body_file" | tr -d ' ')"
  marker_found=false
  error=false
  if grep -Fq "$marker" "$body_file"; then
    marker_found=true
  fi
  if [[ "$code" != "200" || "$marker_found" != "true" ]]; then
    error=true
  fi
  jq -nc \
    --arg side "$side" \
    --arg method "$method" \
    --arg url "$url" \
    --arg marker "$marker" \
    --argjson status "$code" \
    --argjson bytes "$bytes" \
    --argjson markerFound "$marker_found" \
    --argjson error "$error" \
    '{side:$side,method:$method,url:$url,marker:$marker,status:$status,bytes:$bytes,markerFound:$markerFound,error:$error}' >>"$requests"
}

http_get() {
  local side="$1"
  local path="$2"
  local marker="$3"
  local url="http://127.0.0.1:${v1_port}${path}"
  if [[ "$side" == "v2" ]]; then
    url="http://127.0.0.1:${v2_port}${path}"
  fi
  local body="$work/body"
  local code
  code="$(curl -sS -o "$body" -w '%{http_code}' --max-time 60 "$url" || true)"
  [[ "$code" =~ ^[0-9]{3}$ ]] || code=000
  record_request "$side" "GET" "$url" "$marker" "$body" "$code"
}

mcp_tools_list() {
  local side="$1"
  local path="$2"
  local port="$v1_port"
  if [[ "$side" == "v2" ]]; then
    port="$v2_port"
  fi
  local url="http://127.0.0.1:${port}${path}"
  local init_body="$work/mcp-init.body"
  local init_headers="$work/mcp-init.headers"
  local init_code session list_body list_code
  init_code="$(curl -sS -D "$init_headers" -o "$init_body" -w '%{http_code}' --max-time 60 \
    -X POST \
    -H 'content-type: application/json' \
    -H 'accept: application/json, text/event-stream' \
    --data '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"measure-v2-resources","version":"1"}}}' \
    "$url" || true)"
  [[ "$init_code" =~ ^[0-9]{3}$ ]] || init_code=000
  record_request "$side" "POST" "$url" '"protocolVersion"' "$init_body" "$init_code"
  session="$(grep -i '^mcp-session-id:' "$init_headers" | awk '{print $2}' | tr -d '\r' || true)"
  list_body="$work/mcp-list.body"
  list_code="$(curl -sS -o "$list_body" -w '%{http_code}' --max-time 60 \
    -X POST \
    -H 'content-type: application/json' \
    -H 'accept: application/json, text/event-stream' \
    -H "mcp-session-id: ${session}" \
    --data '{"jsonrpc":"2.0","id":2,"method":"tools/list"}' \
    "$url" || true)"
  [[ "$list_code" =~ ^[0-9]{3}$ ]] || list_code=000
  record_request "$side" "POST" "$url" 'list_watchlists' "$list_body" "$list_code"
}

v1_cpu_a="$(tree_cpu_ticks "$v1_pid")"
v2_cpu_a="$(tree_cpu_ticks "$v2_pid")"
http_get v2 /v2 "Watch Now"
http_get v1 / "Watch Now"
http_get v2 /v2/watchlists "Marvel Cinematic Universe"
http_get v1 /watchlists "Marvel Cinematic Universe"
mcp_tools_list v2 /v2/mcp
mcp_tools_list v1 /mcp
v1_cpu_b="$(tree_cpu_ticks "$v1_pid")"
v2_cpu_b="$(tree_cpu_ticks "$v2_pid")"
v1_active_rss="$(tree_rss_kib "$v1_pid")"
v2_active_rss="$(tree_rss_kib "$v2_pid")"
v1_hwm="$(tree_hwm_kib "$v1_pid")"
v2_hwm="$(tree_hwm_kib "$v2_pid")"
v1_active_procs="$(process_table "$v1_pid")"
v2_active_procs="$(process_table "$v2_pid")"
v1_active_cpu="$(ticks_to_s $((v1_cpu_b - v1_cpu_a)))"
v2_active_cpu="$(ticks_to_s $((v2_cpu_b - v2_cpu_a)))"
load_after="$(cut -d' ' -f1-3 /proc/loadavg)"
error_count="$(jq -s 'map(select(.error)) | length' "$requests")"
request_count="$(jq -s 'length' "$requests")"
git_head="$(git -C "$root" rev-parse HEAD)"
combined_rss=$((v1_idle_median + v2_idle_median))
active_both_rss=$((v1_active_rss + v2_active_rss))
build_plus_launch="$(awk -v a="$build_seconds" -v b="$launch_seconds" 'BEGIN { printf "%.3f", a + b }')"

image_status="INCONCLUSIVE"
image_reason="podman and docker are not on PATH, so image bytes were not read"
image_lines='[]'
container_bin=""
if command -v podman >/dev/null 2>&1; then
  container_bin="podman"
elif command -v docker >/dev/null 2>&1; then
  container_bin="docker"
fi
if [[ -n "$container_bin" ]]; then
  mapfile -t found_images < <("$container_bin" images --format '{{.Repository}}:{{.Tag}} {{.Size}}' | grep -i janus || true)
  if [[ ${#found_images[@]} -eq 0 ]]; then
    image_reason="${container_bin} is installed and has no local image whose name contains janus. This script does not build images."
  else
    image_status="measured"
    image_reason="Local ${container_bin} images whose names contain janus. This script does not build images."
    image_lines="$(printf '%s\n' "${found_images[@]}" | jq -R . | jq -s .)"
  fi
fi

document="$(jq -n \
  --arg recordedAt "$(date -u +%Y-%m-%dT%H:%M:%SZ)" \
  --arg gitHead "$git_head" \
  --arg runId "$run_id" \
  --arg loadBefore "$load_before" \
  --arg loadAfter "$load_after" \
  --argjson nproc "$(nproc)" \
  --argjson clkTck "$clk_tck" \
  --argjson devtoolsPort "$devtools_port" \
  --argjson binaryExistedBefore "$([[ $binary_existed -eq 1 ]] && printf true || printf false)" \
  --argjson binaryBytes "$binary_bytes" \
  --argjson buildSeconds "$build_seconds" \
  --arg imageStatus "$image_status" \
  --arg imageReason "$image_reason" \
  --argjson imageLines "$image_lines" \
  --argjson v1Startup "$v1_startup" \
  --argjson v2Startup "$v2_startup" \
  --argjson v1ReadyStatus "$v1_ready_status" \
  --argjson v2ReadyStatus "$v2_ready_status" \
  --argjson v1Pid "$v1_pid" \
  --argjson v2Pid "$v2_pid" \
  --argjson launchSeconds "$launch_seconds" \
  --argjson migrateSeconds "$migrate_seconds" \
  --argjson buildPlusLaunch "$build_plus_launch" \
  --argjson watchlists "$watchlists" \
  --argjson items "$items" \
  --argjson dbBytes "$db_bytes" \
  --argjson walBytes "$wal_bytes" \
  --argjson shmBytes "$shm_bytes" \
  --argjson v1Rss1 "$v1_rss_1" --argjson v1Rss2 "$v1_rss_2" --argjson v1Rss3 "$v1_rss_3" \
  --argjson v2Rss1 "$v2_rss_1" --argjson v2Rss2 "$v2_rss_2" --argjson v2Rss3 "$v2_rss_3" \
  --argjson v1IdleMedian "$v1_idle_median" --argjson v2IdleMedian "$v2_idle_median" \
  --argjson v1IdleCpu "$v1_idle_cpu" --argjson v2IdleCpu "$v2_idle_cpu" \
  --argjson v1ActiveRss "$v1_active_rss" --argjson v2ActiveRss "$v2_active_rss" \
  --argjson v1ActiveCpu "$v1_active_cpu" --argjson v2ActiveCpu "$v2_active_cpu" \
  --argjson v1Hwm "$v1_hwm" --argjson v2Hwm "$v2_hwm" \
  --argjson combinedRss "$combined_rss" --argjson activeBothRss "$active_both_rss" \
  --argjson errorCount "$error_count" --argjson requestCount "$request_count" \
  --argjson v1IdleProcs "$v1_idle_procs" --argjson v2IdleProcs "$v2_idle_procs" \
  --argjson v1ActiveProcs "$v1_active_procs" --argjson v2ActiveProcs "$v2_active_procs" \
  --slurpfile requests "$requests" \
  '{
    schemaVersion: 1,
    issue: 273,
    recordedAt: $recordedAt,
    gitHead: $gitHead,
    runCount: 1,
    readyPollSeconds: 0.1,
    verdict: "no production winner",
    productionComparison: "INCONCLUSIVE",
    verdictReason: "v1 is the Vite dev server and v2 is an unstripped debug binary on the seeded demo SQLite. Image size and a cold release build were not measured. The figures describe this one verify launch.",
    limiter: "The v1 number includes the Vite dev process tree. The v2 number is the debug janus-v2 tree. A gap between them can be the build profile.",
    machine: {nproc: $nproc, clkTck: $clkTck, loadAverageBefore: $loadBefore, loadAverageAfter: $loadAfter, tanstackDevtoolsPort: $devtoolsPort},
    dataset: {runId: $runId, watchlists: $watchlists, items: $items, databaseBytes: $dbBytes, walBytes: $walBytes, shmBytes: $shmBytes},
    build: {
      v2Debug: {
        profile: "debug",
        command: "cargo build --manifest-path v2/Cargo.toml --locked",
        binaryBytes: $binaryBytes,
        incrementalSeconds: $buildSeconds,
        binaryExistedBefore: $binaryExistedBefore,
        coldReleaseBuild: "INCONCLUSIVE",
        coldReleaseReason: "A cold release build was not run. incrementalSeconds is this cargo invocation only."
      },
      v1DevServer: {
        status: "INCONCLUSIVE",
        reason: "The measured v1 process is Vite dev. It has no separate server binary in this probe, and the production bundle was not built."
      }
    },
    imageSize: {status: $imageStatus, reason: $imageReason, localImages: $imageLines},
    startup: {
      definition: "Wall seconds from /proc starttime of the server pid to the first ready poll that matched. The poll interval is readyPollSeconds, so differences smaller than that are inside the noise.",
      v1: {pid: $v1Pid, wallSeconds: $v1Startup, readyHttpStatus: $v1ReadyStatus, readyPath: "/watchlists", readyMarker: "Marvel Cinematic Universe"},
      v2: {pid: $v2Pid, wallSeconds: $v2Startup, readyHttpStatus: $v2ReadyStatus, readyPath: "/v2/health/ready", readyMarker: "Database compatibility validated"}
    },
    runtime: {
      idle: {
        definition: "Process-tree VmRSS in KiB, three samples about 1s apart, after ready and a 1s pause. idleCpuSeconds is process CPU across that window.",
        samples: 3,
        v1: {rssKib: [$v1Rss1, $v1Rss2, $v1Rss3], rssKibMedian: $v1IdleMedian, idleCpuSeconds: $v1IdleCpu, processes: $v1IdleProcs},
        v2: {rssKib: [$v2Rss1, $v2Rss2, $v2Rss3], rssKibMedian: $v2IdleMedian, idleCpuSeconds: $v2IdleCpu, processes: $v2IdleProcs}
      },
      active: {
        definition: "Process CPU seconds during one interleaved read workload. RSS is the tree VmRSS just after that workload. rssHwmSumKib is the sum of each process VmHWM, not a simultaneous peak.",
        order: ["v2 GET /v2", "v1 GET /", "v2 GET /v2/watchlists", "v1 GET /watchlists", "v2 MCP initialize and tools/list", "v1 MCP initialize and tools/list"],
        v1: {cpuSeconds: $v1ActiveCpu, rssKibAfter: $v1ActiveRss, rssHwmSumKib: $v1Hwm, processes: $v1ActiveProcs},
        v2: {cpuSeconds: $v2ActiveCpu, rssKibAfter: $v2ActiveRss, rssHwmSumKib: $v2Hwm, processes: $v2ActiveProcs}
      }
    },
    workload: {requestCount: $requestCount, errorCount: $errorCount, requests: $requests},
    combined: {
      definition: "verify launch with --no-build on one seeded SQLite, both servers resident. migrateAndSeedSeconds is launch start until the v2 pid exists, so it includes port setup. launchWallSeconds includes migrate, seed, and both startups in verify order (v2, then v1). buildPlusLaunchSeconds adds the incremental debug cargo time.",
      migrateAndSeedSeconds: $migrateSeconds,
      launchWallSeconds: $launchSeconds,
      buildPlusLaunchSeconds: $buildPlusLaunch,
      coexistenceRssKibMedian: $combinedRss,
      coexistenceRssKibAfterWorkload: $activeBothRss
    }
  }')"

if [[ -n "$out" ]]; then
  mkdir -p "$(dirname "$out")"
  printf '%s\n' "$document" >"$out"
  printf 'wrote %s\n' "$out" >&2
else
  printf '%s\n' "$document"
fi

if [[ "$error_count" != "0" ]]; then
  printf 'Workload error count is %s\n' "$error_count" >&2
  exit 1
fi
