# Running QuickQuickSend with Docker behind Caddy

Two containers: `qqs-relay` passes the encrypted files on, `qqs-web` serves the app. Your own Caddy does HTTPS in front of them. Transfers use WebSocket; WebTransport is off in this setup.

GitHub does the building (see [Releasing](#releasing)): the images go to `ghcr.io`, and each release carries a small archive with the scripts. The server needs neither git nor the source code.

## First time

Needs Docker with the Compose plugin, and a domain that points to the server. Ports 80 and 443 must reach Caddy; nothing else needs to be open.

1. Download `quickquicksend.tar.gz` from the latest release and unpack it:

   ```bash
   curl -fL https://github.com/<owner>/<repository>/releases/latest/download/quickquicksend.tar.gz | tar -xz
   cd quickquicksend
   ./qqs.sh setup
   ```

   `setup` asks for the domain, where Caddy runs, the monthly traffic, the speed and the largest file, suggesting a value for each. It writes `.env` and `relay.toml` and prints a block for your Caddyfile.
2. Add that block to your Caddyfile and reload Caddy.
3. `./qqs.sh start`

Both services listen only on the Caddy container's network, or on `127.0.0.1` when Caddy runs on the host.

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
| `./qqs.sh alert` | Sends a message if the server is down or back, or the month's traffic passed 70, 80 or 100 %; see [Alerts](#alerts) |

`update` downloads while the old version keeps running, so people are cut off only for the few seconds of the switch. If the new version does not become healthy, the old one is started again.

Rooms live in memory, so stopping or switching versions **ends the open rooms**. The commands that do so say how many are open and ask first; `--yes` skips the question.

## Settings

Two files next to the script; `setup` creates them and updates leave them alone. Change them with `./qqs.sh config`, or edit them and run `./qqs.sh restart`; both refuse values the relay would not accept.

| Name | Example | Note |
| :--- | :--- | :--- |
| `domain` | `domain=send.example.com` | The Caddyfile needs the new block too |
| `network` | `network=caddy_default` | `network=` when Caddy runs on the host |
| `relay-port`, `web-port` | `web-port=9001` | Only for a Caddy on the host |
| `traffic` | `traffic=500GB` | Per month; also sets the limit per day |
| `speed` | `speed=200` | Mbit/s; one room gets at most half |
| `file-size` | `file-size=5` | GiB, 1 to 5 |
| `alert-url` | `alert-url=https://ntfy.sh/<topic>` | Where `alert` sends its messages; empty turns them off |
| `<section>.<key>` | `per_ip.max_open_rooms=5` | Any limit in `relay.toml` |

* `.env`: the domain and how to reach Caddy.
* `relay.toml`: limits such as file size, people per room, rooms per address and monthly traffic. Every line starts with `#` and shows the default; remove the `#` to change it. `relay.example.toml` is the full reference and is replaced by updates.

The defaults allow 8 TB a month, sized for Oracle Cloud: **lower `monthly_egress` if your provider includes less traffic.**

If something stands in front of Caddy (Cloudflare, a load balancer), set `trusted_proxies` in Caddy for it. Otherwise all visitors count as one address and share one quota.

## Alerts

`./qqs.sh alert` checks the server and tells you, once per change, when the relay stops answering or answers again, and when this month's traffic passes 70, 80 or 100 % of `traffic`. At 80 % new rooms get the smaller saver limits, and at 100 % new rooms are refused until the budget resets.

Messages go to an [ntfy](https://ntfy.sh) topic: install the ntfy app, subscribe to a topic name nobody can guess, then:

```bash
./qqs.sh config alert-url=https://ntfy.sh/<your topic>
./qqs.sh alert test
crontab -e   # add: */10 * * * * /path/to/quickquicksend/qqs.sh alert
```

A self-hosted ntfy works the same way. What was last sent is kept in `.alert-state` next to the script.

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
