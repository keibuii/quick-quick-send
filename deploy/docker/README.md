# Running QuicQuicSend with Docker behind Caddy

Two containers: `qqs-relay` passes the encrypted files on, `qqs-web` serves the app. Your own Caddy does HTTPS in front of them. Transfers use WebSocket; WebTransport is off in this setup.

## First time

Needs Docker with the Compose and Buildx plugins, git, several GB of free disk for the build, and a domain that points to the server.

1. Get the code onto the server (see [Getting the code there](#getting-the-code-there)).
2. Prepare:

   ```bash
   cd quicquicsend/deploy/docker
   ./qqs.sh setup
   ```

   It asks for the domain, looks for a Caddy container, writes `.env` and prints a block for your Caddyfile.
3. Add that block to your Caddyfile and reload Caddy.
4. `./qqs.sh start`. The first build takes a while on a small server.

Ports 80 and 443 must reach Caddy; nothing else needs to be open. Both services listen only on the Caddy container's network, or on `127.0.0.1` when Caddy runs on the host.

## Commands

| Command | What it does |
| :--- | :--- |
| `./qqs.sh start` | Starts the server, also after a reboot if you had stopped it |
| `./qqs.sh stop` | Stops it |
| `./qqs.sh restart` | Restarts it and applies changes to `.env` |
| `./qqs.sh update` | Pulls new code if there is a git remote, builds, switches over |
| `./qqs.sh rollback` | Goes back to the version before the last update |
| `./qqs.sh status` | Containers, open rooms, data sent today and this month |
| `./qqs.sh logs` | Follows the logs |
| `./qqs.sh caddy` | Prints the Caddyfile block again |

`update` builds while the old version keeps running, so people are cut off only for the few seconds of the switch. If the new version does not become healthy, the old one is started again.

Rooms live in memory, so stopping or switching versions **ends the open rooms**. The commands that do so say how many are open and ask first; `--yes` skips the question.

## Settings

Everything is in `deploy/docker/.env` (never committed). Any limit in [`config/relay.example.toml`](../../config/relay.example.toml) can be overridden there as `QQS_<SECTION>__<KEY>`, for example `QQS_BUDGET__MONTHLY_EGRESS=2TB`. The defaults allow 8 TB a month, sized for Oracle Cloud: **lower this if your provider includes less traffic.**

If something stands in front of Caddy (Cloudflare, a load balancer), set `trusted_proxies` in Caddy for it. Otherwise all visitors count as one address and share one quota.

## Getting the code there

With a private git repository: `git clone` it on the server; `./qqs.sh update` pulls from then on.

Without one, push straight to the server over SSH:

```bash
# once, from your computer
ssh user@server 'git init -b main quicquicsend && git -C quicquicsend config receive.denyCurrentBranch updateInstead'
git remote add server user@server:quicquicsend
git push server main

# for each update
git push server main
ssh -t user@server 'cd quicquicsend/deploy/docker && ./qqs.sh update'
```
