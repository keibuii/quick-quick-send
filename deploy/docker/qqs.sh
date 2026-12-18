#!/usr/bin/env bash
# Runs QuicQuicSend with Docker behind an existing Caddy.
# Guide: deploy/docker/README.md in the repository.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")"
readonly IMAGES=(quicquicsend-relay quicquicsend-web)
assume_yes=false

usage() {
  cat <<'TEXT'
Usage: ./qqs.sh <command>

  setup      ask for domain, Caddy and limits; write .env and relay.toml
  config     change those settings later, then restart to apply them
  caddy      print the block to add to your Caddyfile
  start      start the server (downloads it the first time)
  stop       stop the server
  restart    restart the server, applying changes to .env and relay.toml
  update     download the newest version and switch over; goes back by
             itself if the new version does not become healthy
  rollback   switch back to the version before the last update
  status     containers, open rooms and data sent
  logs       follow the logs (add qqs-relay or qqs-web for one of them)

stop, restart, update and rollback end the rooms that are open, and ask first.
Add --yes to skip the question.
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

# --- setup -------------------------------------------------------------------

# The network of a running Caddy container; nothing if Caddy is on the host.
find_caddy_network() {
  local id
  id="$(docker ps --format '{{.ID}} {{.Image}} {{.Names}}' |
    grep -v quicquicsend | grep -i caddy | head -n 1 | cut -d' ' -f1 || true)"
  [[ -n "$id" ]] || return 0
  # Containers on the networks Docker creates itself cannot find each other by name.
  docker inspect -f '{{range $name, $_ := .NetworkSettings.Networks}}{{println $name}}{{end}}' "$id" |
    grep -vxE 'bridge|host|none' | grep . | head -n 1 || true
}

# ask <question> <current value> <pattern>: asks until the answer fits.
ask() {
  local answer
  while true; do
    read -rp "$1${2:+ [$2]}: " answer || die "this needs answers; run it in a terminal"
    answer="${answer:-$2}"
    [[ -n "$2" && "$answer" == "$2" || "$answer" =~ ^($3)$ ]] && break
    echo "  \"$answer\" does not fit here, please try again." >&2
  done
  echo "$answer"
}

readonly NUMBER='[1-9][0-9]{0,7}'

setup() {
  [[ ! -f .env || ! -f relay.toml ]] || die "already set up; to change something: ./qqs.sh config"
  [[ -f .env ]] || cp .env.example .env.new
  ask_settings
  echo
  echo "Saved in .env (domain, Caddy) and relay.toml (limits)."
  echo
  echo "Next:"
  echo "1. Add this to your Caddyfile and reload Caddy:"
  echo
  caddy
  echo
  echo "2. ./qqs.sh start"
}

# Asks the same questions again, suggesting what is set now.
config() {
  local caddy_before limits_before
  caddy_before="$(caddy)"
  limits_before="$(cat relay.toml)"
  ask_settings
  echo
  if [[ "$(caddy)" != "$caddy_before" ]]; then
    echo "Replace the block in your Caddyfile with this one and reload Caddy:"
    echo
    caddy
    echo
  elif [[ "$(cat relay.toml)" == "$limits_before" ]]; then
    echo "Nothing changed."
    return 0
  fi
  if [[ -z "$(image_id "${IMAGES[0]}:latest")" ]]; then
    echo "Saved. Next: ./qqs.sh start"
  elif [[ "$(ask "Restart the server now to apply this? y/n" y '[yYnN]')" == [yY] ]]; then
    restart
  else
    echo "Saved. It applies after ./qqs.sh restart."
  fi
}

# Writes the files only after the last answer, so stopping half way changes nothing.
ask_settings() {
  [[ ! -f .env ]] || cp .env .env.new
  if [[ -f relay.toml ]]; then cp relay.toml relay.toml.new; else default_limits > relay.toml.new; fi
  trap 'rm -f .env.new relay.toml.new' EXIT
  echo "Press Enter to take the value in [brackets]."
  echo
  ask_address
  ask_limits
  chmod 644 relay.toml.new # read by another user inside the container
  mv .env.new .env
  mv relay.toml.new relay.toml
}

ask_address() {
  local domain network port
  domain="$(setting QQS_DOMAIN .env.new)"
  domain="$(ask "Domain people will open, e.g. send.example.com" "$domain" '[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+')"
  set_address QQS_DOMAIN "$domain"
  network="$(ask_caddy_network)"
  set_address QQS_CADDY_NETWORK "$network"
  [[ -z "$network" ]] || return 0
  port="$(ask "Free local port for the relay" "$(setting QQS_RELAY_PORT .env.new)" "$NUMBER")"
  set_address QQS_RELAY_PORT "$port"
  port="$(ask "Free local port for the web app" "$(setting QQS_WEB_PORT .env.new)" "$NUMBER")"
  set_address QQS_WEB_PORT "$port"
}

ask_caddy_network() {
  local current in_docker=n network
  current="$(setting QQS_CADDY_NETWORK .env.new)"
  # Set up before without a network means: Caddy is on this host.
  [[ -n "$current" || -f .env ]] || current="$(find_caddy_network)"
  [[ -z "$current" ]] || in_docker=y
  in_docker="$(ask "Does Caddy run in Docker? y/n" "$in_docker" '[yYnN]')"
  [[ "$in_docker" == [yY] ]] || return 0
  [[ -n "$current" ]] || current="$(find_caddy_network)"
  while true; do
    network="$(ask "Docker network Caddy is on" "$current" '[A-Za-z0-9_.-]+')"
    docker network inspect "$network" >/dev/null 2>&1 && break
    echo "  There is no network \"$network\"; see: docker network ls" >&2
  done
  echo "$network"
}

ask_limits() {
  local old new
  old="$(limit budget monthly_egress)"
  new="$(ask "Traffic your server may send per month, e.g. 500GB or 2TB" "$old" "$NUMBER(GB|TB)")"
  [[ "$new" == "$old" ]] || set_monthly_traffic "$new"
  old="$(limit bandwidth global_egress)"
  new="$(ask "Speed the app may use, e.g. 200Mbit/s" "$old" "$NUMBER(Mbit/s)?")"
  [[ "$new" == "$old" ]] || set_speed "${new%Mbit/s}"
  old="$(limit file max_file_size)"
  new="$(ask "Largest file, 1GiB to 5GiB" "$old" '[1-5](GiB)?')"
  set_limit file max_file_size "${new%GiB}GiB"
}

set_monthly_traffic() {
  local gigabytes="${1%?B}"
  [[ "$1" != *TB ]] || gigabytes=$((gigabytes * 1000))
  set_limit budget monthly_egress "$1"
  # An average day, and half as much again for busy ones.
  set_limit budget daily_egress "$((gigabytes * 1000 / 20))MB"
}

set_speed() {
  set_limit bandwidth global_egress "$1Mbit/s"
  set_limit bandwidth room_egress_max "$(($1 * 1000 / 2))Kbit/s"
}

# Every limit with its default, commented out: only lines the owner changes
# count, so new defaults and new settings arrive with an update.
default_limits() {
  echo "# Limits of this server. Remove the # in front of a line to change it,"
  echo "# then run ./qqs.sh restart. Lines with # show the default."
  echo
  awk '/^\[/ { shown = !/^\[(server|transport|runtime)/ }
    shown && /^[a-z]/ { $0 = "# " $0 }
    shown' relay.example.toml
}

# limit <section> <key>: the value in relay.toml, whether set or the default.
limit() {
  sed -nE "/^\[$1\]/,/^\[/ s|^(# )?$2 *= \"([^\"]*)\".*|\2|p" relay.toml.new
}

# set_limit <section> <key> <value>: the same key can exist in two sections.
set_limit() {
  [[ "$(limit "$1" "$2")" != "$3" ]] || return 0
  local changed
  changed="$(sed -E "/^\[$1\]/,/^\[/ s|^(# )?($2 *= )\"[^\"]*\"|\2\"$3\"|" relay.toml.new)"
  echo "$changed" > relay.toml.new
}

set_address() {
  local changed
  changed="$(sed "s|^$1=.*|$1=$2|" .env.new)"
  echo "$changed" > .env.new
}

caddy() {
  need_setup
  local relay=qqs-relay:8080 web=qqs-web:8080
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
  compose exec -T qqs-relay curl -fsS http://127.0.0.1:8080/metrics 2>/dev/null |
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
  if [[ -z "$(image_id "${IMAGES[0]}:latest")" ]]; then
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
  compose run --rm --no-deps -T qqs-relay \
    --config /etc/quicquicsend/server.toml --check-config >/dev/null ||
    die "relay.toml has a mistake (see above); nothing was changed"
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
    quicquicsend-relay:latest
}

gigabytes() {
  awk '{ printf "%.2f GB\n", $1 / 1e9 }'
}

# --- versions ----------------------------------------------------------------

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
    docker tag "$source-$image:latest" "quicquicsend-$image:next"
    docker rmi "$source-$image:latest" >/dev/null
  done
  docker run --rm quicquicsend-web:next tar -cC /kit . | tar -x
}

switch_to_next() {
  confirm_ending_rooms
  local first_install=false
  [[ -n "$(image_id "${IMAGES[0]}:latest")" ]] || first_install=true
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
  docker image prune -f --filter label=app=quicquicsend >/dev/null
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
    config | stop | restart | status | rollback) need_setup && "$command" ;;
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
