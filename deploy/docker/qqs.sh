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
  sed -n "s/^$1=//p" .env | tail -n 1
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

# ask <question> <default> <pattern>: asks until the answer fits.
ask() {
  local answer
  while true; do
    read -rp "$1${2:+ [$2]}: " answer || die "setup needs answers; run it in a terminal"
    answer="${answer:-$2}"
    [[ "$answer" =~ ^($3)$ ]] && break
    echo "  \"$answer\" does not fit here, please try again." >&2
  done
  echo "$answer"
}

readonly NUMBER='[1-9][0-9]{0,7}'

# Keeps files that exist, so it can be run again.
setup() {
  echo "Press Enter to take the value in [brackets]."
  if [[ -f .env ]]; then echo "Keeping .env."; else write_env; fi
  if [[ -f relay.toml ]]; then echo "Keeping relay.toml."; else write_relay_config; fi
  echo
  echo "Saved in .env (domain, Caddy) and relay.toml (limits)."
  echo "To be asked again, delete the file and run setup once more."
  echo
  echo "Next:"
  echo "1. Add this to your Caddyfile and reload Caddy:"
  echo
  caddy
  echo
  echo "2. ./qqs.sh start"
}

write_env() {
  local domain network relay_port=8480 web_port=8481
  echo
  domain="$(ask "Domain people will open, e.g. send.example.com" "" '[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+')"
  network="$(ask_caddy_network)"
  if [[ -z "$network" ]]; then
    relay_port="$(ask "Free local port for the relay" "$relay_port" "$NUMBER")"
    web_port="$(ask "Free local port for the web app" "$web_port" "$NUMBER")"
  fi
  sed -e "s/^QQS_DOMAIN=.*/QQS_DOMAIN=$domain/" \
    -e "s/^QQS_CADDY_NETWORK=.*/QQS_CADDY_NETWORK=$network/" \
    -e "s/^QQS_RELAY_PORT=.*/QQS_RELAY_PORT=$relay_port/" \
    -e "s/^QQS_WEB_PORT=.*/QQS_WEB_PORT=$web_port/" .env.example > .env
}

ask_caddy_network() {
  local found in_docker=n network
  found="$(find_caddy_network)"
  [[ -z "$found" ]] || in_docker=y
  in_docker="$(ask "Does Caddy run in Docker? y/n" "$in_docker" '[yYnN]')"
  [[ "$in_docker" == [yY] ]] || return 0
  while true; do
    network="$(ask "Docker network Caddy is on" "$found" '[A-Za-z0-9_.-]+')"
    docker network inspect "$network" >/dev/null 2>&1 && break
    echo "  There is no network \"$network\"; see: docker network ls" >&2
  done
  echo "$network"
}

# Every limit with its default, commented out: only lines the owner changes
# count, so new defaults and new settings arrive with an update.
write_relay_config() {
  local monthly speed file_size
  echo
  monthly="$(ask "Traffic your server may send per month, in GB" 8000 "$NUMBER")"
  speed="$(ask "Speed the app may use, in Mbit/s" 400 "$NUMBER")"
  file_size="$(ask "Largest file, in GiB (1 to 5)" 2 '[1-5]')"
  {
    echo "# Limits of this server. Remove the # in front of a line to change it,"
    echo "# then run ./qqs.sh restart. Lines with # show the default."
    echo
    awk '/^\[/ { shown = !/^\[(server|transport|runtime)/ }
      shown && /^[a-z]/ { $0 = "# " $0 }
      shown' relay.example.toml
  } > relay.toml
  chmod 644 relay.toml # read by another user inside the container
  if [[ "$monthly" != 8000 ]]; then
    set_limit budget monthly_egress "${monthly}GB"
    # An average day, and half as much again for busy ones.
    set_limit budget daily_egress "$((monthly * 1000 / 20))MB"
  fi
  if [[ "$speed" != 400 ]]; then
    set_limit bandwidth global_egress "${speed}Mbit/s"
    set_limit bandwidth room_egress_max "$((speed * 1000 / 2))Kbit/s"
  fi
  [[ "$file_size" == 2 ]] || set_limit file max_file_size "${file_size}GiB"
}

# set_limit <section> <key> <value>: the same key can exist in two sections.
set_limit() {
  local changed
  changed="$(sed -E "/^\[$1\]/,/^\[/ s|^# ($2 *= )\"[^\"]*\"|\1\"$3\"|" relay.toml)"
  echo "$changed" > relay.toml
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
    stop | restart | status | rollback) need_setup && "$command" ;;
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
