#!/usr/bin/env bash
# Load test of docs/plan/test-plan.md §3 (performance and resources): ROOMS rooms
# transferring at once × RECEIVERS receivers on the real relay (--config, sample
# config), then an abrupt disconnect, then the same load again to spot leaks.
# Runs natively on this machine; relay metrics and RSS are sampled every second.
# Usage: deploy/bench/rooms.sh   (env: ROOMS RECEIVERS SIZE_MIB HOST_MBPS KILL_AFTER)
set -euo pipefail
cd "$(dirname "$0")/../.."

ROOMS=${ROOMS:-20}
RECEIVERS=${RECEIVERS:-5}
SIZE_MIB=${SIZE_MIB:-64}
HOST_MBPS=${HOST_MBPS:-30}
KILL_AFTER=${KILL_AFTER:-30}
GRACE_S=15
PORT=${PORT:-8443}
OUT_DIR=${OUT_DIR:-$(mktemp -d)}
ORIGIN="https://localhost:$PORT"
mkdir -p "$OUT_DIR/state"

cargo build -q --release -p qqs-relay -p qqs-loadtest

# All simulated peers share one IP, so the per-IP quotas are lifted; every
# other limit stays as in the sample config.
export QQS_SERVER__WS_LISTEN="127.0.0.1:$PORT" \
  QQS_SERVER__STATE_DIR="$OUT_DIR/state" \
  QQS_SERVER__ALLOWED_ORIGINS="[\"$ORIGIN\"]" \
  QQS_SERVER__METRICS_ALLOW='["127.0.0.1/32"]' \
  QQS_TRANSPORT__WT_MODE=off \
  QQS_ROOM__DISCONNECT_GRACE="${GRACE_S}s" \
  QQS_PER_IP__MAX_OPEN_ROOMS=1000 \
  QQS_PER_IP__MAX_CONNECTIONS=2000 \
  QQS_PER_IP__ROOM_CREATE_RATE=10000/hour \
  QQS_PER_IP__JOIN_RATE=10000/min \
  RUST_LOG=${RUST_LOG:-warn}

target/release/qqs-relay --config config/relay.example.toml --dev-self-signed \
  2>"$OUT_DIR/relay.log" &
RELAY=$!
trap 'kill $RELAY ${SAMPLER:-} 2>/dev/null || true' EXIT

metrics() { curl -ksf "$ORIGIN/metrics"; }
metric() { metrics | awk -v k="$1" '$1 == k { print $2 }'; }
until metrics >/dev/null 2>&1; do
  kill -0 $RELAY 2>/dev/null || { cat "$OUT_DIR/relay.log"; exit 1; }
  sleep 0.2
done

sample() {
  echo "t,phase,rss_mib,connections,rooms,transfer_rooms,buffered_mib,bytes_out"
  while true; do
    metrics | awk -v t="$(date +%s)" -v phase="$(cat "$OUT_DIR/phase")" \
      -v rss="$(ps -o rss= -p $RELAY)" '
      { m[$1] = $2 }
      END { printf "%s,%s,%.0f,%s,%s,%s,%.1f,%s\n", t, phase, rss / 1024,
            m["qqs_connections"], m["qqs_rooms"], m["qqs_transfer_rooms"],
            m["qqs_buffered_bytes"] / 1048576, m["qqs_bytes_out_total"] }' || true
    sleep 1
  done
}
phase() { echo "$1" >"$OUT_DIR/phase"; echo "== $1" >&2; }
# exec: a background `loadtest &` is then the load generator itself, so
# `kill -9 $!` drops its connections at once.
loadtest() {
  exec target/release/qqs-loadtest --api --relay-host localhost --ws-port "$PORT" \
    --origin "$ORIGIN" --rooms "$ROOMS" --receivers "$RECEIVERS" \
    --size-mib "$SIZE_MIB" --host-mbps "$HOST_MBPS" --verify "$@"
}
# settle: waits until no one is connected and, a seat being kept for
# disconnect_grace, until every room, transfer slot and buffered byte is gone.
settle() {
  local deadline=$((SECONDS + GRACE_S + 60))
  until [[ "$(metric qqs_connections)" == 0 && "$(metric qqs_rooms)" == 0 &&
    "$(metric qqs_transfer_rooms)" == 0 && "$(metric qqs_buffered_bytes)" == 0 ]]; do
    ((SECONDS < deadline)) || { echo "relay did not settle" >&2; return 1; }
    sleep 1
  done
}
idle() { # idle <label>: relay state once no one is connected
  echo "{\"label\":\"$1\",\"rss_mib\":$(($(ps -o rss= -p $RELAY) / 1024)),\"connections\":$(metric qqs_connections),\"rooms\":$(metric qqs_rooms),\"transfer_rooms\":$(metric qqs_transfer_rooms),\"buffered_bytes\":$(metric qqs_buffered_bytes)}" |
    tee -a "$OUT_DIR/results.jsonl"
}

phase idle; sample >"$OUT_DIR/samples.csv" & SAMPLER=$!
idle "start"

phase run1
(loadtest --label "run1 ${ROOMS}x${RECEIVERS}") | tee -a "$OUT_DIR/results.jsonl"
settle
idle "after run1"

phase killed
loadtest --label "killed" >/dev/null 2>&1 & LOAD=$!
sleep "$KILL_AFTER"
kill -9 $LOAD; wait $LOAD 2>/dev/null || true
settle
idle "after kill -9"

phase run2
(loadtest --label "run2 ${ROOMS}x${RECEIVERS}") | tee -a "$OUT_DIR/results.jsonl"
settle
idle "end"

phase done
echo "Results: $OUT_DIR (results.jsonl, samples.csv, relay.log)" >&2
awk -F, 'NR > 1 { if (!($2 in r)) order[++n] = $2
    if ($3 > r[$2]) r[$2] = $3; if ($7 > b[$2]) b[$2] = $7 }
  END { for (i = 1; i <= n; i++) printf "%-7s peak RSS %5d MiB, peak buffered %6.1f MiB\n", order[i], r[order[i]], b[order[i]] }' \
  "$OUT_DIR/samples.csv" >&2
