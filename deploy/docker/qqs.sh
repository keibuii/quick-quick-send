#!/usr/bin/env bash
# Runs QuickQuickSend with Docker behind an existing Caddy.
# Guide: deploy/docker/README.md in the repository.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")"
readonly IMAGES=(quickquicksend-relay quickquicksend-web)
assume_yes=false
# shellcheck source=deploy/docker/settings.sh
source ./settings.sh

usage() {
  cat <<'TEXT'
Usage: ./qqs.sh <command>

Set up
  setup            ask for domain, Caddy and limits; write .env and relay.toml
  caddy            print the block to add to your Caddyfile

Run
  start            start the server (downloads it the first time)
  stop             stop the server
  restart          restart the server, applying changes to .env and relay.toml
  status           containers, version, open rooms and data sent
  logs             follow the logs (add qqs-relay or qqs-web for one of them)
  alert            tell alert-url if the server is down or back, or the month's
                   traffic passed 70, 80 or 100 %; run it from cron
  alert test       send a test message to alert-url

Change settings
  config                     ask the setup questions again
  config <name>=<value> ...  change only these, for example:
                               ./qqs.sh config traffic=2TB speed=300
  config list                show every name and its value

  Names: domain, network, relay-port, web-port, traffic (per month), speed
  (Mbit/s), file-size (GiB), alert-url, or any limit of relay.toml, for
  example per_ip.max_open_rooms.

Versions
  update           download the newest version and switch over; goes back by
                   itself if the new version does not become healthy
  rollback         switch back to the version before the last update

  help             this text

stop, restart, update, rollback and applying a config change end the rooms
that are open, and ask first. Add --yes to skip the questions.
TEXT
}

die() {
  echo "error: $*" >&2
  exit 1
}

setting() {
  sed -n "s/^$1=//p" "${2:-.env}" | tail -n 1
}

need_setup() {
  [[ -f .env && -f relay.toml ]] || die "run ./qqs.sh setup first"
}

compose() {
  local placement=compose.ports.yaml
  [[ -z "$(setting QQS_CADDY_NETWORK)" ]] || placement=compose.network.yaml
  docker compose -f compose.yaml -f "$placement" "$@"
}

caddy() {
  need_setup
  local relay=qqs-relay:8480 web=qqs-web:8481
  if [[ -z "$(setting QQS_CADDY_NETWORK)" ]]; then
    relay="127.0.0.1:$(setting QQS_RELAY_PORT)"
    web="127.0.0.1:$(setting QQS_WEB_PORT)"
  fi
  cat <<TEXT
$(setting QQS_DOMAIN) {
	@relay path /api/* /v1/*
	handle @relay {
		reverse_proxy $relay
	}
	handle {
		reverse_proxy $web
	}
}
TEXT
}

# --- running -----------------------------------------------------------------

metric() {
  compose exec -T qqs-relay curl -fsS http://127.0.0.1:8480/metrics 2>/dev/null |
    sed -n "s/^$1 //p" || true
}

# Rooms live in the relay's memory, so stopping it ends them.
confirm_ending_rooms() {
  local rooms
  rooms="$(metric qqs_rooms)"
  if [[ "$assume_yes" == true || -z "$rooms" || "$rooms" == 0 ]]; then
    return 0
  fi
  [[ -t 0 ]] || die "$rooms room(s) open; add --yes to end them"
  local answer
  read -rp "$rooms room(s) open will end. Continue? [y/N] " answer
  [[ "$answer" == [yY]* ]] || die "cancelled"
}

start() {
  if ! is_installed; then
    fetch
    switch_to_next
  else
    check_config
    switch_to_latest
  fi
}

switch_to_latest() {
  compose up -d --wait --wait-timeout 90
}

stop() {
  confirm_ending_rooms
  compose stop
}

# A typo must not take a running server down.
check_config() {
  compose run --rm --no-deps -T qqs-relay --config /dev/stdin --check-config \
    < "${1:-relay.toml}" >/dev/null ||
    die "the limits have a mistake (see above); nothing was changed"
}

restart() {
  check_config
  confirm_ending_rooms
  compose up -d --force-recreate --wait --wait-timeout 90
}

status() {
  compose ps --all
  local rooms
  rooms="$(metric qqs_rooms)"
  [[ -n "$rooms" ]] || return 0
  echo
  echo "Version:         $(version)"
  echo "Open rooms:      $rooms"
  echo "Sent today:      $(metric qqs_budget_daily_egress_bytes | gigabytes)"
  echo "Sent this month: $(metric qqs_budget_monthly_egress_bytes | gigabytes)"
}

version() {
  docker image inspect -f '{{index .Config.Labels "org.opencontainers.image.version"}}' \
    quickquicksend-relay:latest
}

gigabytes() {
  awk '{ printf "%.2f GB\n", $1 / 1e9 }'
}

# --- alerts ------------------------------------------------------------------

readonly ALERT_STATE=.alert-state
# Percent of the month's traffic, highest first.
readonly ALERT_LEVELS=(100 80 70)

# Each change is told once: the state file remembers what was last sent.
alert() {
  local url
  url="$(setting QQS_ALERT_URL)"
  [[ -n "$url" ]] || die "no alert address; set one: ./qqs.sh config alert-url=https://ntfy.sh/<topic>"
  if [[ "${1:-}" == test ]]; then
    notify "$url" "Alerts from $(setting QQS_DOMAIN) work." || die "could not reach $url"
    return 0
  fi
  local was_down level used limit
  was_down="$(alert_state down)"
  level="$(alert_state level)"
  used="$(metric qqs_budget_monthly_egress_bytes)"
  limit="$(metric qqs_budget_monthly_limit_bytes)"
  if [[ -z "$used" || -z "$limit" ]]; then
    if [[ "$was_down" != 1 ]]; then
      notify "$url" "The relay on $(setting QQS_DOMAIN) is not answering. See ./qqs.sh status." &&
        save_alert_state 1 "${level:-0}"
    fi
    return 0
  fi
  if [[ "$was_down" == 1 ]]; then
    notify "$url" "The relay on $(setting QQS_DOMAIN) answers again." || return 0
  fi
  local reached
  reached="$(traffic_level "$used" "$limit")"
  if ((reached > ${level:-0})); then
    notify "$url" "$(traffic_message "$reached" "$used" "$limit" "$(metric qqs_budget_mode)")" ||
      return 0
  fi
  # Also lower: a new month started.
  save_alert_state 0 "$reached"
}

notify() {
  curl -fsS -m 10 -H "Title: QuickQuickSend" -d "$2" "$1" >/dev/null
}

alert_state() {
  [[ ! -f "$ALERT_STATE" ]] || setting "$1" "$ALERT_STATE"
}

save_alert_state() {
  printf 'down=%s\nlevel=%s\n' "$1" "$2" > "$ALERT_STATE"
}

# The highest of ALERT_LEVELS that <used> bytes have reached of <limit>, or 0.
traffic_level() {
  local percent level
  percent="$(awk -v used="$1" -v limit="$2" 'BEGIN { printf "%d", (limit > 0 ? used * 100 / limit : 0) }')"
  for level in "${ALERT_LEVELS[@]}"; do
    if ((percent >= level)); then
      echo "$level"
      return 0
    fi
  done
  echo 0
}

# traffic_message <level> <used> <limit> <qqs_budget_mode>
traffic_message() {
  local text
  text="$(setting QQS_DOMAIN) has passed $1 % of this month's traffic ($(gigabytes <<< "$2") of $(gigabytes <<< "$3"))."
  case "$4" in
    1) text="$text Saver mode: new rooms get smaller limits." ;;
    2) text="$text New rooms are refused until the budget resets." ;;
  esac
  echo "$text To allow more: ./qqs.sh config traffic=..."
}

# --- versions ----------------------------------------------------------------

is_installed() {
  [[ -n "$(image_id "${IMAGES[0]}:latest")" ]]
}

image_id() {
  docker image inspect -f '{{.Id}}' "$1" 2>/dev/null || true
}

# Downloads under another name, so the running version is left alone. The web
# image carries this script and the Compose files, which then always match.
fetch() {
  local source image
  source="$(setting QQS_IMAGE)"
  [[ -n "$source" ]] || die "QQS_IMAGE is not set in .env"
  for image in relay web; do
    docker pull "$source-$image:latest" ||
      die "cannot download; if the images are private, run: docker login ghcr.io"
    docker tag "$source-$image:latest" "quickquicksend-$image:next"
    docker rmi "$source-$image:latest" >/dev/null
  done
  docker run --rm quickquicksend-web:next tar -cC /kit . | tar -x
}

switch_to_next() {
  confirm_ending_rooms
  local first_install=false
  is_installed || first_install=true
  promote_next
  if ! switch_to_latest; then
    compose logs --tail 30 >&2
    [[ "$first_install" == false ]] || die "the server did not start"
    echo "The new version did not become healthy; going back." >&2
    swap_versions
    switch_to_latest
    docker rmi "${IMAGES[@]/%/:previous}" >/dev/null # broken, so never roll back to it
    die "update failed, the old version is running again"
  fi
  docker image prune -f --filter label=app=quickquicksend >/dev/null
  echo "Running version $(version)."
}

# next -> latest -> previous. Nothing moves when there was nothing new,
# so that `previous` stays a different version.
promote_next() {
  local image changed=false
  for image in "${IMAGES[@]}"; do
    [[ "$(image_id "$image:next")" == "$(image_id "$image:latest")" ]] || changed=true
  done
  for image in "${IMAGES[@]}"; do
    if [[ "$changed" == true && -n "$(image_id "$image:latest")" ]]; then
      docker tag "$image:latest" "$image:previous"
    fi
    docker tag "$image:next" "$image:latest"
    docker rmi "$image:next" >/dev/null
  done
}

swap_versions() {
  local image latest previous
  for image in "${IMAGES[@]}"; do
    latest="$(image_id "$image:latest")"
    previous="$(image_id "$image:previous")"
    docker tag "$previous" "$image:latest"
    docker tag "$latest" "$image:previous"
  done
}

rollback() {
  [[ -n "$(image_id "${IMAGES[0]}:previous")" ]] || die "there is no previous version"
  confirm_ending_rooms
  swap_versions
  switch_to_latest
  echo "Switched back. Run ./qqs.sh rollback again to undo."
}

# -----------------------------------------------------------------------------

main() {
  local args=() arg
  for arg in "$@"; do
    if [[ "$arg" == --yes ]]; then assume_yes=true; else args+=("$arg"); fi
  done
  local command="${args[0]:-help}"
  case "$command" in
    help | -h | --help) usage ;;
    setup | caddy) "$command" ;;
    start) need_setup && start ;;
    config) need_setup && config "${args[@]:1}" ;;
    stop | restart | status | rollback) need_setup && "$command" ;;
    alert) need_setup && alert "${args[@]:1}" ;;
    update)
      need_setup
      fetch
      exec ./qqs.sh switch-to-next "$@" # this script may just have been replaced
      ;;
    switch-to-next) switch_to_next ;;
    logs) need_setup && compose logs -f --tail 100 "${args[@]:1}" ;;
    *) usage >&2 && die "unknown command: $command" ;;
  esac
}

main "$@"
