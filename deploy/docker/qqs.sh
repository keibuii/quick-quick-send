#!/usr/bin/env bash
# Runs QuickQuickSend with Docker behind an existing Caddy.
# Guide: deploy/docker/README.md in the repository.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")"
readonly IMAGES=(quickquicksend-relay quickquicksend-web)
assume_yes=false
refused_candidate="" # its version, once the owner has said no to it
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

Change settings
  config                     ask the setup questions again
  config <name>=<value> ...  change only these, for example:
                               ./qqs.sh config traffic=2TB speed=300
  config list                show every name and its value

  Names: domain, network, listen, caddy-ip, relay-port, web-port, traffic (per
  month), speed (Mbit/s), file-size (GiB), healthcheck-url, or any limit of
  relay.toml, for example per_ip.max_open_rooms.

  Caddy on another server, over a private network:
    ./qqs.sh config listen=<private IP here> caddy-ip=<private IP of Caddy>

Versions
  update           download the newest version and switch over; goes back by
                   itself if the new version does not become healthy. Asks
                   first if you want a release candidate, when there is one
  rollback         switch back to the version before the last update

  help             this text

stop, restart, update, rollback and applying a config change end the rooms
that are open, and ask first. Add --yes to skip the questions; it never
installs a release candidate.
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
  # Set up by an older version, which left .env readable by everyone.
  [[ ! -O .env ]] || chmod 600 .env
}

compose() {
  local placement=compose.ports.yaml caddy_ip network
  caddy_ip="$(setting QQS_CADDY_IP)"
  network="$(setting QQS_CADDY_NETWORK)"
  # `config` calls this before and after a change; the old Caddy must not stay trusted.
  unset QQS_TRUSTED_PROXIES
  if [[ -n "$network" ]]; then
    check_caddy_network
    placement=compose.network.yaml
    QQS_TRUSTED_PROXIES="$(subnets_of "$network")"
    export QQS_TRUSTED_PROXIES
  elif [[ -n "$caddy_ip" ]]; then
    # Other machines of the private network could fake X-Forwarded-For.
    export QQS_TRUSTED_PROXIES="[\"$caddy_ip/32\"]"
  fi
  docker compose -f compose.yaml -f "$placement" "$@"
}

# The subnets of Docker network $1 as a TOML array, read by the relay. It
# believes X-Forwarded-For from there, so whatever else is on it could fake one.
subnets_of() {
  docker network inspect \
    -f '[{{range $i, $c := .IPAM.Config}}{{if $i}}, {{end}}"{{$c.Subnet}}"{{end}}]' "$1"
}

check_caddy_network() {
  local network
  network="$(setting QQS_CADDY_NETWORK)"
  [[ -z "$network" ]] || network_usable "$network" ||
    die "cannot use Docker network \"$network\"; choose the one Caddy is on: ./qqs.sh config network=<name>"
}

note_missing_caddy() {
  local network
  network="$(setting QQS_CADDY_NETWORK)"
  if [[ -n "$network" && -z "$(caddy_container "$network")" ]]; then
    echo "Note: no Caddy container runs on network $network; the site answers 502 without one." >&2
  fi
}

caddy() {
  need_setup
  local relay=qqs-relay:8480 web=qqs-web:8481
  if [[ -z "$(setting QQS_CADDY_NETWORK)" ]]; then
    local ip
    ip="$(setting QQS_LISTEN_IP)"
    relay="${ip:-127.0.0.1}:$(setting QQS_RELAY_PORT)"
    web="${ip:-127.0.0.1}:$(setting QQS_WEB_PORT)"
  fi
  cat <<TEXT
$(setting QQS_DOMAIN) {
	@relay path /api/* /v1/*
	handle @relay {
		# A Caddy reload would otherwise drop every transfer at once.
		reverse_proxy $relay {
			stream_close_delay 5m
		}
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
    bring_up
  fi
}

# bring_up [option of docker compose up]...
bring_up() {
  compose up -d "$@" --wait --wait-timeout 90 || return
  note_missing_caddy
}

stop() {
  confirm_ending_rooms
  compose stop
}

# A typo must not take a running server down.
# check_config [relay.toml] [.env]
check_config() {
  check_addresses "${2:-.env}"
  check_listen_ip "$(setting QQS_LISTEN_IP "${2:-.env}")"
  # Without the ports or network of .env, which may be what is being changed.
  docker compose -f compose.yaml run --rm --no-deps -T qqs-relay --config /dev/stdin --check-config \
    < "${1:-relay.toml}" >/dev/null ||
    die "the limits have a mistake (see above); nothing was changed"
}

# Docker notices only after stopping the old container that it cannot listen on
# an address, so try it on a free port first.
check_listen_ip() {
  [[ -z "$1" ]] ||
    docker run --rm -p "$1::8480" --entrypoint true quickquicksend-relay:latest ||
    die "this server cannot listen on $1 (see above); nothing was changed"
}

restart() {
  check_config
  confirm_ending_rooms
  bring_up --force-recreate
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
  version_of quickquicksend-relay:latest
}

version_of() {
  docker image inspect -f '{{index .Config.Labels "org.opencontainers.image.version"}}' "$1"
}

gigabytes() {
  awk '{ printf "%.2f GB\n", $1 / 1e9 }'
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
  local source image tag=latest
  source="$(setting QQS_IMAGE)"
  [[ -n "$source" ]] || die "QQS_IMAGE is not set in .env"
  if wants_candidate "$source-relay:rc"; then tag=rc; fi
  for image in relay web; do
    pull "$source-$image:$tag"
    if [[ "$image" == relay ]]; then keep_newer "$source-relay:$tag"; fi
    docker tag "$source-$image:$tag" "quickquicksend-$image:next"
    docker rmi "$source-$image:$tag" >/dev/null
  done
  docker run --rm quickquicksend-web:next tar -cC /kit . | tar -x
}

# Leaves the script when there is nothing to download, saying why.
pull() {
  local error
  # Only the errors are caught: the progress still goes to the terminal.
  if { error="$(docker pull "$1" 2>&1 >&3)"; } 3>&1; then return 0; fi
  # "Not found" can also mean "no access", but not right after the candidate
  # was downloaded from the same place.
  if [[ -z "$refused_candidate" || ! "$error" =~ not\ found|manifest\ unknown ]]; then
    echo "$error" >&2
    die "cannot download; if the images are private, run: docker login ghcr.io"
  elif is_installed; then
    echo "Staying on $(version); there is no final version yet."
    exit 0
  fi
  die "there is no final version yet; to install $refused_candidate, run ./qqs.sh start in a terminal and answer y"
}

# `rc` is the newest version of any kind: a release candidate only until the
# final version is out. Nobody gets a candidate without saying yes to it.
wants_candidate() {
  local image="$1" candidate answer=n
  docker pull --quiet "$image" >/dev/null 2>&1 || return 1 # there never was one
  candidate="$(version_of "$image")"
  if [[ "$candidate" == *-* ]]; then
    if is_installed && [[ "$candidate" == "$(version)" ]]; then
      return 0
    fi
    echo "Release candidate $candidate is available. It is still being tested."
    if [[ "$assume_yes" == false && -t 0 ]]; then
      read -rp "Install it? [y/N] " answer
    else
      echo "Not installing it: run ./qqs.sh update in a terminal to choose it."
    fi
    [[ "$answer" != [yY]* ]] || return 0
    refused_candidate="$candidate"
  fi
  docker rmi "$image" >/dev/null
  return 1
}

# Whoever runs a candidate and refuses the next one must not end up on the
# final version from before it.
keep_newer() {
  local image="$1" running offered
  is_installed || return 0
  running="$(version)"
  offered="$(version_of "$image")"
  if [[ "$running" == *-* ]] && is_older "$offered" "$running"; then
    docker rmi "$image" >/dev/null
    echo "Staying on $running; the newest final version is $offered."
    exit 0
  fi
}

# v1.2.0-rc.1 comes before v1.2.0: `sort -V` puts `~` first, but not `-`.
is_older() {
  local a="${1/-/"~"}" b="${2/-/"~"}"
  [[ "$a" != "$b" && "$(printf '%s\n' "$a" "$b" | sort -V | head -n 1)" == "$a" ]]
}

switch_to_next() {
  check_caddy_network # before any version moves
  confirm_ending_rooms
  local first_install=false
  is_installed || first_install=true
  promote_next
  if ! bring_up; then
    compose logs --tail 30 >&2
    [[ "$first_install" == false ]] || die "the server did not start"
    echo "The new version did not become healthy; going back." >&2
    swap_versions
    bring_up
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
  bring_up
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
