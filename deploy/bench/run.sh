#!/usr/bin/env bash
# Runs the benchmark matrix of docs/plan/test-plan.md §2 (B2–B4) in Docker and
# appends one JSON line per run to $OUT. Network profiles use tc netem on both
# containers, so RTT and loss are split between the two directions.
set -euo pipefail
cd "$(dirname "$0")"
OUT=${OUT:-results.jsonl}
# Clean runs need large files for stable CPU numbers; lossy TCP only reaches
# tens of Mbit/s, so lossy runs use small files.
SIZE_CLEAN=${SIZE_CLEAN:-2048}
SIZE_LOSSY=${SIZE_LOSSY:-32}

dc() { docker compose "$@"; }
netem() { # netem <profile>: clean | 40ms-1pct
  for s in relay loadtest; do
    dc exec -T "$s" tc qdisc del dev eth0 root 2>/dev/null || true
    if [ "$1" != clean ]; then
      dc exec -T "$s" tc qdisc add dev eth0 root netem delay 20ms loss 0.5% limit 100000
    fi
  done
}
run() { # run <network> <label> <loadtest args...>
  local net=$1 label=$2; shift 2
  local load; load=$(dc exec -T relay cat /proc/loadavg | cut -d' ' -f1)
  local line
  line=$(dc exec -T loadtest qqs-loadtest --relay-host relay --stats relay:9100 --label "$label" "$@") \
    || line='{"label":"'"$label"'","error":true}'
  echo "${line%\}},\"network\":\"$net\",\"vm_load1\":$load}" | tee -a "$OUT"
}

dc up -d --build --wait
trap 'dc down >/dev/null 2>&1' EXIT
for net in clean 40ms-1pct; do
  netem "$net"
  if [ "$net" = clean ]; then size=$SIZE_CLEAN; b4=64; else size=$SIZE_LOSSY; b4=16; fi
  for t in ws wt; do
    for n in 1 5; do
      run "$net" "B2/B3 $t 1->$n" --transport "$t" --receivers "$n" --size-mib "$size"
    done
    run "$net" "B4 $t 20 rooms" --transport "$t" --rooms 20 --receivers 2 --size-mib "$b4" --host-mbps 30
    if [ "$net" = clean ]; then
      run "$net" "lag $t" --transport "$t" --receivers 3 --size-mib 256 --slow-receiver-mbps 20
    fi
  done
done
