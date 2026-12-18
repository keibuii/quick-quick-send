#!/usr/bin/env bash
# Runs QuicQuicSend with Docker behind an existing Caddy. See README.md.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")"
readonly IMAGES=(quicquicsend-relay quicquicsend-web)
assume_yes=false

usage() {
  cat <<'TEXT'
Usage: ./qqs.sh <command>

  setup      ask for the domain, find Caddy, write .env
  caddy      print the block to add to your Caddyfile
  start      start the server (builds it the first time)
  stop       stop the server
  restart    restart the server, applying changes to .env
  update     get new code if there is a git remote, build, switch over;
             goes back by itself if the new version does not become healthy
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
  [[ -f .env ]] || die "run ./qqs.sh setup first"
}

compose() {
  local placement=compose.ports.yaml
  [[ -z "$(setting QQS_CADDY_NETWORK)" ]] || placement=compose.network.yaml
  docker compose -f compose.yaml -f "$placement" "$@"
}

# Without it Compose falls back to the old builder, which cannot read our Dockerfile.
need_buildx() {
  docker buildx version >/dev/null 2>&1 ||
    die "Docker's buildx plugin is missing (docker-buildx-plugin, or docker-buildx on Ubuntu)"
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

setup() {
  [[ ! -f .env ]] || die ".env exists already; edit it, then ./qqs.sh restart"
  local domain network
  read -rp "Domain people will open (e.g. send.example.com): " domain
  domain="${domain#https://}"
  domain="${domain%/}"
  [[ "$domain" =~ ^[A-Za-z0-9.-]+$ ]] || die "not a domain: $domain"
  network="$(find_caddy_network)"
  sed -e "s/^QQS_DOMAIN=.*/QQS_DOMAIN=$domain/" \
    -e "s/^QQS_CADDY_NETWORK=.*/QQS_CADDY_NETWORK=$network/" .env.example > .env
  if [[ -n "$network" ]]; then
    echo "Found Caddy in Docker, on network \"$network\"."
  else
    echo "No Caddy container on a network of its own found; assuming Caddy runs on this host."
    echo "If it does run in Docker, set QQS_CADDY_NETWORK in .env."
  fi
  echo
  caddy
  echo
  echo "Next: add the block above to your Caddyfile, reload Caddy, then ./qqs.sh start"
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
    build_and_switch
  else
    switch_to_latest
  fi
}

switch_to_latest() {
  compose up -d --no-build --wait --wait-timeout 90
}

stop() {
  confirm_ending_rooms
  compose stop
}

restart() {
  confirm_ending_rooms
  compose up -d --no-build --force-recreate --wait --wait-timeout 90
}

status() {
  compose ps --all
  local rooms
  rooms="$(metric qqs_rooms)"
  [[ -n "$rooms" ]] || return 0
  echo
  echo "Open rooms:      $rooms"
  echo "Sent today:      $(metric qqs_budget_daily_egress_bytes | gigabytes)"
  echo "Sent this month: $(metric qqs_budget_monthly_egress_bytes | gigabytes)"
}

gigabytes() {
  awk '{ printf "%.2f GB\n", $1 / 1e9 }'
}

# --- versions ----------------------------------------------------------------

image_id() {
  docker image inspect -f '{{.Id}}' "$1" 2>/dev/null || true
}

pull_code() {
  if git rev-parse --abbrev-ref '@{upstream}' >/dev/null 2>&1; then
    git pull --ff-only
  else
    echo "No git remote to pull from; building the code that is here."
  fi
}

# Runs as a new process: pulling may have replaced this very script.
# Builds under another tag, so a failed build leaves the running version alone.
build_and_switch() {
  need_buildx
  QQS_TAG=next compose build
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
  echo "Updated."
}

# next -> latest -> previous. Nothing moves when the build changed nothing,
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
      pull_code
      exec ./qqs.sh build-and-switch "$@"
      ;;
    build-and-switch) build_and_switch ;;
    logs) need_setup && compose logs -f --tail 100 "${args[@]:1}" ;;
    *) usage >&2 && die "unknown command: $command" ;;
  esac
}

main "$@"
