# Running QuicQuicSend with Docker behind Caddy

Two containers: `qqs-relay` passes the encrypted files on, `qqs-web` serves the app. Your own Caddy does HTTPS in front of them. Transfers use WebSocket; WebTransport is off in this setup.

GitHub builds the images: every push to `main` that passes CI publishes `ghcr.io/<owner>/<repository>-relay` and `-web`, for amd64 and arm64. The server needs neither git nor the source code.

## First time

Needs Docker with the Compose plugin, and a domain that points to the server. Ports 80 and 443 must reach Caddy; nothing else needs to be open.

1. If the images are private, log in once with a classic GitHub token that has only the `read:packages` scope (it is asked for as the password):

   ```bash
   docker login ghcr.io -u <github-user>
   ```
2. Unpack the scripts, which travel inside the web image:

   ```bash
   mkdir quicquicsend && cd quicquicsend
   docker run --rm ghcr.io/<owner>/<repository>-web tar -cC /kit . | tar -x
   ./qqs.sh setup
   ```

   `setup` asks for the domain, looks for a Caddy container, writes `.env` and prints a block for your Caddyfile.
3. Add that block to your Caddyfile and reload Caddy.
4. `./qqs.sh start`

Both services listen only on the Caddy container's network, or on `127.0.0.1` when Caddy runs on the host.

## Commands

| Command | What it does |
| :--- | :--- |
| `./qqs.sh start` | Starts the server, also after a reboot if you had stopped it |
| `./qqs.sh stop` | Stops it |
| `./qqs.sh restart` | Restarts it and applies changes to `.env` |
| `./qqs.sh update` | Downloads the newest images and scripts, switches over |
| `./qqs.sh rollback` | Goes back to the version before the last update |
| `./qqs.sh status` | Containers, version, open rooms, data sent today and this month |
| `./qqs.sh logs` | Follows the logs |
| `./qqs.sh caddy` | Prints the Caddyfile block again |

`update` downloads while the old version keeps running, so people are cut off only for the few seconds of the switch. If the new version does not become healthy, the old one is started again.

Rooms live in memory, so stopping or switching versions **ends the open rooms**. The commands that do so say how many are open and ask first; `--yes` skips the question.

## Settings

Everything is in `.env` next to the script; updates leave it alone. Any limit in `relay.example.toml` ([source](../../config/relay.example.toml)) can be overridden there as `QQS_<SECTION>__<KEY>`, for example `QQS_BUDGET__MONTHLY_EGRESS=2TB`. The defaults allow 8 TB a month, sized for Oracle Cloud: **lower this if your provider includes less traffic.**

If something stands in front of Caddy (Cloudflare, a load balancer), set `trusted_proxies` in Caddy for it. Otherwise all visitors count as one address and share one quota.
