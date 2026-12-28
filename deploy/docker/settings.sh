# shellcheck shell=bash
# The setup and config commands of qqs.sh, which sources this file.
#
# Changes are made to .env.new and relay.toml.new, which replace the real files
# only once everything is known to be fine.

readonly NUMBER='[1-9][0-9]{0,7}'
# What the settings with a name of their own accept.
readonly DOMAIN_PATTERN='[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+'
readonly NETWORK_PATTERN='[A-Za-z0-9_.-]+'
readonly BUILT_IN_NETWORKS='bridge|host|none'
# Private networks, and 100.64.0.0/10 for Tailscale: the relay must not be public.
readonly OCTET='(25[0-5]|2[0-4][0-9]|1[0-9][0-9]|[1-9]?[0-9])'
readonly PRIVATE_IP_PATTERN="(10\.$OCTET|192\.168|172\.(1[6-9]|2[0-9]|3[01])|100\.(6[4-9]|[7-9][0-9]|1[01][0-9]|12[0-7]))\.$OCTET\.$OCTET"
readonly TRAFFIC_PATTERN="$NUMBER(GB|TB)"
readonly SPEED_PATTERN="$NUMBER(Mbit/s)?"
readonly FILE_SIZE_PATTERN='[1-5](GiB)?'
# No & or |: the value goes through sed.
readonly URL_PATTERN='https?://[A-Za-z0-9._~:/?#@!()*+,;=%-]+'

# --- commands ----------------------------------------------------------------

setup() {
  [[ ! -f .env || ! -f relay.toml ]] || die "already set up; to change something: ./qqs.sh config"
  open_draft
  ask_settings
  save_draft
  echo
  echo "Saved in .env (domain, Caddy) and relay.toml (limits)."
  echo
  echo "Next:"
  echo "1. Add this to your Caddyfile and reload Caddy:"
  echo
  caddy
  echo
  echo "2. ./qqs.sh start"
  firewall_note
}

firewall_note() {
  local caddy_ip
  caddy_ip="$(setting QQS_CADDY_IP)"
  [[ -n "$caddy_ip" ]] || return 0
  cat <<TEXT

Caddy is on another server: in the firewall of your provider, let only $caddy_ip
reach ports $(setting QQS_RELAY_PORT) and $(setting QQS_WEB_PORT) of this one. Docker's ports get past ufw.
TEXT
}

# config                  asks the setup questions again
# config list             shows the settings and their values
# config <name>=<value>…  changes only these
config() {
  local caddy_before change
  caddy_before="$(caddy)"
  open_draft
  if [[ "${1:-}" == list ]]; then
    list_settings
    return 0
  elif [[ $# -gt 0 ]]; then
    for change in "$@"; do
      [[ "$change" == *=* ]] || die "expected name=value, not \"$change\""
      change_setting "${change%%=*}" "${change#*=}"
    done
  else
    ask_settings
  fi
  if cmp -s .env .env.new && cmp -s relay.toml relay.toml.new; then
    echo "Nothing changed."
    return 0
  fi
  check_addresses .env.new
  if is_installed; then check_config relay.toml.new .env.new; fi
  save_draft
  if [[ "$(caddy)" != "$caddy_before" ]]; then
    printf '\nReplace the block in your Caddyfile with this one and reload Caddy:\n\n'
    caddy
    firewall_note
    echo
  fi
  apply_settings
}

apply_settings() {
  if ! is_installed; then
    echo "Saved. Next: ./qqs.sh start"
  elif [[ "${assume_yes:-false}" == true ]] ||
    [[ "$(ask "Saved. Restart the server now to apply it? y/n" y '[yYnN]')" == [yY] ]]; then
    restart
  else
    echo "It applies after ./qqs.sh restart."
  fi
}

list_settings() {
  cat <<TEXT
domain=$(setting QQS_DOMAIN)
network=$(setting QQS_CADDY_NETWORK)
listen=$(setting QQS_LISTEN_IP)
caddy-ip=$(setting QQS_CADDY_IP)
relay-port=$(setting QQS_RELAY_PORT)
web-port=$(setting QQS_WEB_PORT)
traffic=$(limit budget.monthly_egress)
speed=$(limit bandwidth.global_egress)
file-size=$(limit file.max_file_size)
healthcheck-url=$(setting QQS_HEALTHCHECK_URL)

Any limit of relay.toml also works by its full name:
TEXT
  local section="" line
  while read -r line; do
    if [[ "$line" =~ ^\[([a-z_]+)\] ]]; then
      section="${BASH_REMATCH[1]}"
    elif [[ "$line" =~ ^(# )?([a-z_]+)\ *=\ (.*) ]]; then
      echo "$section.${BASH_REMATCH[2]}=$(limit "$section.${BASH_REMATCH[2]}")"
    fi
  done < relay.toml
}

# --- draft -------------------------------------------------------------------

open_draft() {
  trap 'rm -f .env.new relay.toml.new' EXIT
  if [[ -f .env ]]; then cp .env .env.new; else cp .env.example .env.new; fi
  chmod 600 .env.new # holds the healthcheck URL; only compose reads it
  [[ ! -f relay.toml ]] || add_new_limits
  if [[ -f relay.toml ]]; then cp relay.toml relay.toml.new; else default_limits > relay.toml.new; fi
  chmod 644 relay.toml.new # read by another user inside the container
}

save_draft() {
  mv .env.new .env
  mv relay.toml.new relay.toml
}

# --- questions ---------------------------------------------------------------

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

ask_settings() {
  echo "Press Enter to take the value in [brackets]."
  echo
  local answer
  answer="$(ask "Domain people will open, e.g. send.example.com" "$(setting QQS_DOMAIN .env.new)" "$DOMAIN_PATTERN")"
  change_setting domain "$answer"
  ask_caddy_server
  answer=""
  if [[ -z "$(setting QQS_CADDY_IP .env.new)" ]]; then answer="$(ask_caddy_network)"; fi
  change_setting network "$answer"
  if [[ -z "$answer" ]]; then
    answer="$(ask "Free local port for the relay" "$(setting QQS_RELAY_PORT .env.new)" "$NUMBER")"
    change_setting relay-port "$answer"
    answer="$(ask "Free local port for the web app" "$(setting QQS_WEB_PORT .env.new)" "$NUMBER")"
    change_setting web-port "$answer"
  fi
  ask_limit traffic budget.monthly_egress "$TRAFFIC_PATTERN" \
    "Traffic your server may send per month, e.g. 500GB or 2TB"
  ask_limit speed bandwidth.global_egress "$SPEED_PATTERN" "Speed the app may use, e.g. 200Mbit/s"
  ask_limit file-size file.max_file_size "$FILE_SIZE_PATTERN" "Largest file, 1GiB to 5GiB"
}

# The current value may be one that only an editor could have put there: keep it then.
ask_limit() {
  local old new
  old="$(limit "$2")"
  new="$(ask "$4" "$old" "$3")"
  [[ "$new" == "$old" ]] || change_setting "$1" "$new"
}

ask_caddy_server() {
  local current elsewhere=n listen="" caddy_ip=""
  current="$(setting QQS_CADDY_IP .env.new)"
  [[ -z "$current" ]] || elsewhere=y
  elsewhere="$(ask "Does Caddy run on another server? y/n" "$elsewhere" '[yYnN]')"
  if [[ "$elsewhere" == [yY] ]]; then
    listen="$(ask "Private IP of this server" "$(setting QQS_LISTEN_IP .env.new)" "$PRIVATE_IP_PATTERN")"
    caddy_ip="$(ask "Private IP of the server with Caddy" "$current" "$PRIVATE_IP_PATTERN")"
  fi
  change_setting listen "$listen"
  change_setting caddy-ip "$caddy_ip"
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
    network="$(ask "Docker network Caddy is on" "$current" "$NETWORK_PATTERN")"
    network_usable "$network" && break
    echo "  Cannot use network \"$network\"; see: docker network ls" >&2
  done
  echo "$network"
}

# Containers on the networks Docker creates itself cannot find each other by name.
network_usable() {
  [[ ! "$1" =~ ^($BUILT_IN_NETWORKS)$ ]] && docker network inspect "$1" >/dev/null 2>&1
}

# The Caddy container on network $1; nothing if there is none.
caddy_container() {
  docker ps --filter "network=$1" --format '{{.ID}} {{.Image}} {{.Names}}' |
    grep -v quickquicksend | grep -i caddy | head -n 1 | cut -d' ' -f1 || true
}

# The network of a running Caddy container; nothing if Caddy is on the host.
find_caddy_network() {
  local id
  id="$(docker ps --format '{{.ID}} {{.Image}} {{.Names}}' |
    grep -v quickquicksend | grep -i caddy | head -n 1 | cut -d' ' -f1 || true)"
  [[ -n "$id" ]] || return 0
  docker inspect -f '{{range $name, $_ := .NetworkSettings.Networks}}{{println $name}}{{end}}' "$id" |
    grep -vxE "$BUILT_IN_NETWORKS" | grep . | head -n 1 || true
}

# --- values ------------------------------------------------------------------

change_setting() {
  case "$1" in
    domain) need "$1" "$2" "$DOMAIN_PATTERN" && set_address QQS_DOMAIN "$2" ;;
    network) # empty: Caddy runs on this host
      [[ -z "$2" ]] || need "$1" "$2" "$NETWORK_PATTERN"
      [[ -z "$2" ]] || network_usable "$2" || die "cannot use Docker network \"$2\"; see: docker network ls"
      set_address QQS_CADDY_NETWORK "$2"
      ;;
    listen) set_private_ip QQS_LISTEN_IP "$@" ;;
    caddy-ip) set_private_ip QQS_CADDY_IP "$@" ;;
    relay-port) need "$1" "$2" "$NUMBER" && set_address QQS_RELAY_PORT "$2" ;;
    web-port) need "$1" "$2" "$NUMBER" && set_address QQS_WEB_PORT "$2" ;;
    traffic) need "$1" "$2" "$TRAFFIC_PATTERN" && set_monthly_traffic "$2" ;;
    speed) need "$1" "$2" "$SPEED_PATTERN" && set_speed "${2%Mbit/s}" ;;
    file-size) need "$1" "$2" "$FILE_SIZE_PATTERN" && set_limit file.max_file_size "${2%GiB}GiB" ;;
    healthcheck-url) # empty: no pings
      [[ -z "$2" ]] || need "$1" "$2" "$URL_PATTERN"
      set_address QQS_HEALTHCHECK_URL "$2"
      ;;
    *)
      [[ "$1" == *.* && -n "$(limit "$1")" ]] ||
        die "there is no setting \"$1\"; see: ./qqs.sh config list"
      need "$1" "$2" '[A-Za-z0-9_./-]+'
      set_limit "$1" "$2"
      ;;
  esac
}

need() {
  [[ "$2" =~ ^($3)$ ]] || die "\"$2\" does not fit $1"
}

# set_private_ip <variable> <name> <value>; empty: Caddy runs on this server.
set_private_ip() {
  [[ -z "$3" ]] || need "$2" "$3" "$PRIVATE_IP_PATTERN"
  set_address "$1" "$3"
}

# The settings that say where Caddy is have to agree with each other.
check_addresses() {
  local listen caddy_ip
  listen="$(setting QQS_LISTEN_IP "$1")"
  caddy_ip="$(setting QQS_CADDY_IP "$1")"
  [[ -n "$listen$caddy_ip" ]] || return 0
  [[ -n "$listen" && -n "$caddy_ip" ]] || die "set both listen and caddy-ip, or neither"
  need listen "$listen" "$PRIVATE_IP_PATTERN"
  need caddy-ip "$caddy_ip" "$PRIVATE_IP_PATTERN"
  [[ -z "$(setting QQS_CADDY_NETWORK "$1")" ]] ||
    die "network is for a Caddy on this server; with caddy-ip, set network= too"
}

set_monthly_traffic() {
  local gigabytes="${1%?B}"
  [[ "$1" != *TB ]] || gigabytes=$((gigabytes * 1000))
  set_limit budget.monthly_egress "$1"
  # An average day, and half as much again for busy ones.
  set_limit budget.daily_egress "$((gigabytes * 1000 / 20))MB"
}

set_speed() {
  set_limit bandwidth.global_egress "$1Mbit/s"
  set_limit bandwidth.room_egress_max "$(($1 * 1000 / 2))Kbit/s"
}

# Every limit with its default, commented out: only lines the owner changes
# count, so new defaults and new settings arrive with an update.
default_limits() {
  echo "# Limits of this server. Remove the # in front of a line to change it,"
  echo "# then run ./qqs.sh restart. Lines with # show the default."
  echo
  # healthcheck_url is a secret: it is set in .env.
  awk '/^\[/ { shown = !/^\[(server|transport|runtime)/ }
    /^healthcheck_url/ { next }
    shown && /^[a-z]/ { $0 = "# " $0 }
    shown' relay.example.toml
}

# limit <section>.<key>: the value, whether it is set or still the default.
limit() {
  sed -nE "/^\[${1%.*}\]/,/^\[/ s/^(# )?${1#*.} *= (\"([^\"]*)\"|([^ ]*)).*/\3\4/p" relay.toml.new
}

# The same key can exist in two sections. Quotes stay as they are in the file.
# Lists the limits an update brought in relay.toml, as commented-out defaults,
# so `config <name>=<value>` finds them, and renews the defaults shown there.
# Only comments change: what the relay runs with does not.
add_new_limits() {
  local merged
  merged="$(awk "$MERGE_LIMITS" <(default_limits) relay.toml)"
  [[ "$merged" == "$(cat relay.toml)" ]] || echo "$merged" > relay.toml
}

# awk over the defaults, then relay.toml: prints relay.toml with its commented
# lines renewed, the default lines of keys it lacks at the end of their section,
# and whole sections it lacks at the end.
# shellcheck disable=SC2016 # awk code, not shell
readonly MERGE_LIMITS='
function section(text) { match(text, /^\[[a-z_.]+\]/); return substr(text, 1, RLENGTH) }
function key(text) { sub(/^# /, "", text); sub(/ *=.*/, "", text); return text }
function finish(   i, k) {
  for (i = 1; i <= count[current]; i++) {
    k = keys[current, i]
    if (!((current, k) in seen)) print lines[current, k]
  }
  for (; blanks > 0; blanks--) print ""
}
FNR == NR {
  if (/^\[/) { s = section($0); order[++sections] = s; header[s] = $0 }
  else if (/^(# )?[a-z_]+ *=/) { k = key($0); keys[s, ++count[s]] = k; lines[s, k] = $0 }
  next
}
/^\[/ { finish(); current = section($0); present[current] = 1; print; next }
/^$/ { blanks++; next }
{
  for (; blanks > 0; blanks--) print ""
  if (current != "" && /^(# )?[a-z_]+ *=/) {
    k = key($0)
    seen[current, k] = 1
    if (/^# / && (current, k) in lines) $0 = lines[current, k]
  }
  print
}
END {
  finish()
  for (i = 1; i <= sections; i++) {
    s = order[i]
    if (s in present) continue
    print ""
    print header[s]
    for (j = 1; j <= count[s]; j++) print lines[s, keys[s, j]]
  }
}'

set_limit() {
  [[ "$(limit "$1")" != "$2" ]] || return 0
  local changed line="^(# )?(${1#*.} *= )"
  changed="$(sed -E "/^\[${1%.*}\]/,/^\[/ {
    s|$line\"[^\"]*\"|\2\"$2\"|
    s|${line}[^\" ]+|\2$2|
  }" relay.toml.new)"
  echo "$changed" > relay.toml.new
}

# Adds the line when an .env from an older version does not have it yet.
set_address() {
  if ! grep -q "^$1=" .env.new; then
    echo "$1=" >> .env.new
  fi
  local changed
  changed="$(sed "s|^$1=.*|$1=$2|" .env.new)"
  echo "$changed" > .env.new
}
