# Running QuickQuickSend with Docker behind Caddy

Two containers: `qqs-relay` passes the encrypted files on, `qqs-web` serves the app. Your own Caddy does HTTPS in front of them. Transfers use WebSocket; WebTransport is off in this setup.

GitHub does the building (see [Releasing](#releasing)): the images go to `ghcr.io`, and each release carries a small archive with the scripts. The server needs neither git nor the source code.

## First time

Needs Docker with the Compose plugin, and a domain that points to the server. Ports 80 and 443 must reach Caddy; nothing else needs to be open.

1. Download `quickquicksend.tar.gz` from a [release](https://github.com/keibuii/quick-quick-send/releases) and unpack it:

   ```bash
   curl -fL https://github.com/keibuii/quick-quick-send/releases/download/v0.1.0-rc.9/quickquicksend.tar.gz | tar -xz
   cd quickquicksend
   ./qqs.sh setup
   ```

   Until `v0.1.0` is final there are only release candidates, so the link names one; take the newest. The first `start` asks whether to install a candidate: answer yes. After that, `releases/latest/download/quickquicksend.tar.gz` always gives the newest final version.

   `setup` asks for the domain, where Caddy runs, the monthly traffic, the speed and the largest file, suggesting a value for each. It writes `.env` and `relay.toml` and prints a block for your Caddyfile.
2. Add that block to your Caddyfile and reload Caddy.
3. `./qqs.sh start`

Both services listen only on the Docker network of the Caddy container, on `127.0.0.1` when Caddy runs on the host, or on a private IP when it runs [on another server](#caddy-on-another-server).

### Caddy in a container

`setup` asks for the Docker network Caddy is on, and both services join it. Best is a network only for Caddy and QuickQuickSend: the relay believes the client address sent from that network, so any other container there could fake one and get around the limits per IP. File contents stay end-to-end encrypted either way.

Create it once with `docker network create qqs-net`, and add it to Caddy's own Compose file, next to the networks already there:

```yaml
services:
  caddy:
    networks: [default, qqs-net]
networks:
  qqs-net:
    external: true
```

Then answer `qqs-net` in `setup`, or later: `./qqs.sh config network=qqs-net`. If the site answers 502, check that Caddy is on that network: `docker network inspect qqs-net`.

**Updating from v0.1.0-rc.8 or older:** those versions connected Caddy to a network named `quickquicksend-edge`, which is no longer used. Make sure Caddy's Compose file has the network that `./qqs.sh config list` shows. After the update, remove `quickquicksend-edge` from that file if you added it, run `docker compose up -d` there, then `docker network rm quickquicksend-edge`.

### Caddy on another server

The two servers need a private network between them: that of your provider, or WireGuard or Tailscale. Say yes to "Does Caddy run on another server?" in `setup`, or later:

```bash
./qqs.sh config network= listen=10.0.0.5 caddy-ip=10.0.0.2   # this server, the one with Caddy
```

Put the printed block in the Caddyfile of the other server. The relay then listens on `listen` only and believes the visitor addresses sent by `caddy-ip` only.

* **Firewall:** let only `caddy-ip` reach ports 8480 and 8481, in the firewall of your provider. Docker's ports get past `ufw`.
* **Encryption:** Caddy talks to this server over plain HTTP. File contents and names are end-to-end encrypted anyway, but session tokens and file sizes are not: use WireGuard or Tailscale if others share the private network.
* **Traffic:** every file passes through both servers.
* **Reboot:** with a VPN, Docker has to start after it, or the address does not exist yet. `./qqs.sh start` fixes it by hand.

To go back to a Caddy on this server: `./qqs.sh config listen= caddy-ip=`.

## Commands

| Command | What it does |
| :--- | :--- |
| `./qqs.sh config` | Asks the setup questions again with the current values, then offers a restart |
| `./qqs.sh config <name>=<value> ...` | Changes only these, e.g. `config traffic=2TB speed=300` |
| `./qqs.sh config list` | Shows every setting and its value |
| `./qqs.sh start` | Starts the server, also after a reboot if you had stopped it |
| `./qqs.sh stop` | Stops it |
| `./qqs.sh restart` | Restarts it and applies changes to `.env` and `relay.toml`, after checking them |
| `./qqs.sh update` | Downloads the newest images and scripts, switches over |
| `./qqs.sh rollback` | Goes back to the version before the last update |
| `./qqs.sh status` | Containers, version, open rooms, data sent today and this month |
| `./qqs.sh logs` | Follows the logs |
| `./qqs.sh caddy` | Prints the Caddyfile block again |

`update` downloads while the old version keeps running, so people are cut off only for the few seconds of the switch. If the new version does not become healthy, the old one is started again.

When a release candidate is out, `update` and the first `start` name it and ask whether to install it. The default is no: you then get the newest final version, or stay where you are if you already run a newer candidate. Before the first final version there is nothing else to install, and the first `start` stops with a message saying so. `--yes` never installs a candidate. Once the final version is out, `update` installs that one.

Rooms live in memory, so stopping or switching versions **ends the open rooms**. The commands that do so say how many are open and ask first; `--yes` skips the question.

## Settings

Two files next to the script; `setup` creates them and updates leave them alone. Change them with `./qqs.sh config`, or edit them and run `./qqs.sh restart`; both refuse values the relay would not accept.

| Name | Example | Note |
| :--- | :--- | :--- |
| `domain` | `domain=send.example.com` | The Caddyfile needs the new block too |
| `network` | `network=caddy_default` | `network=` when Caddy runs on the host |
| `listen`, `caddy-ip` | `listen=10.0.0.5 caddy-ip=10.0.0.2` | Only for a [Caddy on another server](#caddy-on-another-server); set both or neither |
| `relay-port`, `web-port` | `web-port=9001` | Not for a Caddy container on this server |
| `traffic` | `traffic=500GB` | Per month; also sets the limit per day |
| `speed` | `speed=200` | Mbit/s; one room gets at most half |
| `file-size` | `file-size=5` | GiB, 1 to 5 |
| `healthcheck-url` | `healthcheck-url=https://hc-ping.com/<uuid>` | The relay pings it every minute; see [Health checks](#health-checks). Empty turns it off |
| `<section>.<key>` | `per_ip.max_open_rooms=10` | Any limit in `relay.toml` |

* `.env`: the domain, how to reach Caddy, and the healthcheck URL. Only its owner can read it (mode 600), since the URL is a secret.
* `relay.toml`: limits such as file size, people per room, rooms per address and monthly traffic. Every line starts with `#` and shows the default; remove the `#` to change it. `relay.example.toml` is the full reference and is replaced by updates.

The defaults allow 8 TB a month, sized for Oracle Cloud: **lower `monthly_egress` if your provider includes less traffic.**

If something stands in front of Caddy (Cloudflare, a load balancer), set `trusted_proxies` in Caddy for it. Otherwise all visitors count as one address and share one quota.

## Health checks

[healthchecks.io](https://healthchecks.io) (free) tells you, by email, Telegram or other channels, when the relay stops checking in: the relay is down, or the whole machine is. While it runs, the relay pings the check every minute; nothing else is needed on the server.

1. Create a check on healthchecks.io: period 1 minute, grace 5 minutes. Copy its ping URL.
2. `./qqs.sh config healthcheck-url=https://hc-ping.com/<uuid>` and let it restart. Within a minute the check turns green.

Before each ping the relay checks its rooms. When one has been busy with a single command for longer than `monitoring.stuck_after`, it reports a failure instead, with the number of stuck rooms, and healthchecks.io alerts at once. `./qqs.sh restart` then gets it going again (open rooms end).

Both timings are in `relay.toml`, 1 minute each: `./qqs.sh config monitoring.healthcheck_interval=2m monitoring.stuck_after=90s`. `stuck_after` must stay above `capacity.stall_timeout` (30 s), the time the relay may rightly wait for a slow receiver.

Anyone with the URL can fake pings, so it is kept in `.env`, not in `relay.toml`. A failed ping is written to the logs as `healthcheck ping failed`, and a stuck room as `relay unhealthy`.

## Private repository

Both downloads then need an account. Download the archive in the browser and copy it with `scp`, and on the server log in once with a classic GitHub token that has only the `read:packages` scope (it is asked for as the password):

```bash
docker login ghcr.io -u <github-user>
```

## Releasing

```bash
git tag v0.1.0
git push origin v0.1.0
```

Once CI passes for the tag, the images are built for amd64 and arm64 and the release appears with its archive. Then run `./qqs.sh update` on the server. Pushes to `main` only run the tests.

A tag with a hyphen, such as `v0.2.0-rc.1`, is a release candidate: GitHub shows it as a pre-release and the `latest` images stay as they are. Only the `rc` images move, so `./qqs.sh update` mentions it and asks.
