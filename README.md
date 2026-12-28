<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/logo-on-dark.svg">
    <img src="docs/images/logo.svg" alt="QuickQuickSend" width="400">
  </picture>
</h1>

> *Send original photos and files, quick quick.*

A PWA that lets **one sender transfer photos, videos and files to several receivers** on any network or platform, **byte-for-byte identical** to the originals and **end-to-end encrypted**, through a **Rust relay** over WebSocket.

**Status:** release candidates of `v0.1.0` are [out](https://github.com/keibuii/quick-quick-send/releases) and run in production behind Caddy. Sending, receiving, pairing and resuming work, and have been tried by hand on an iPhone and an Android phone. Measurements on the target server and the last security checks are still open, see the [roadmap](docs/plan/roadmap.md).

## What it does

* **Rooms:** one host and up to 5 people, who join with a QR code, a room code and PIN, or a personal single-use invite. The host approves people before they get anything, with 4 emoji to compare on both screens.
* **Original files:** nothing is compressed or re-encoded, and every received file is checked against its SHA-256. A phone's photo picker may convert a photo before the app gets it; the app's help explains how to avoid that.
* **Private:** files are encrypted on the sending device. The relay sees IP addresses, device names, file sizes and who accepts what, never file contents, file names or hashes.
* **Upload once:** the relay passes each chunk on to everyone who accepted the file, and a slow receiver does not hold up the others.
* **Resume:** after a lost connection or a closed browser, only the missing parts are sent again.
* **Both ways:** people in the room can send files back to the host.
* **Limits:** file size, rooms and traffic per address and per month are set in the relay's config. The interface is in Vietnamese and English.

WebTransport is in the relay but deferred and off by default ([ADR-0011](docs/adr/0011-defer-webtransport.md)).

## Repository layout

```text
quick-quick-send/
├── crates/                      # Rust workspace
│   ├── qqs-protocol/            # 12-byte framing, MsgType, codec, validation (lib, no tokio)
│   ├── qqs-relay/               # relay server (bin): WT + WS, room actor, fan-out, quota, budget
│   ├── qqs-crypto-wasm/         # SPAKE2 compiled to WASM for the web client
│   └── qqs-loadtest/            # simulated clients: integration tests and benchmarks
├── web/                         # PWA (Vite + React + TypeScript)
├── protocol/
│   └── test-vectors/            # JSON vectors shared by Rust and TS (protocol + crypto)
├── config/
│   └── relay.example.toml       # sample config for Oracle A1 (1 OCPU / 6 GB)
├── deploy/
│   ├── docker/                  # run in production: Docker behind Caddy (qqs.sh)
│   ├── bench/                   # Docker benchmark (relay pinned to one CPU)
│   ├── systemd/                 # relay service unit
│   ├── sysctl/                  # UDP buffers, BBR
│   └── oracle/                  # firewall (Security List + iptables)
├── scripts/                     # vector generators, doc link check
├── docs/                        # design, security, plan, conventions, ADRs (in Vietnamese)
└── .github/                     # CI and release workflows, Dependabot, PR template
```

## Documentation

The docs are written in Vietnamese. Start at [docs/README.md](docs/README.md):
* Design: [architecture](docs/design/01-architecture.md) · [wire protocol](docs/design/03-wire-protocol.md) · [limits & quota](docs/design/07-limits-and-quota.md)
* Security: [threat model](docs/security/threat-model.md) · [crypto spec](docs/security/crypto-spec.md) · [report a vulnerability](SECURITY.md)
* Conventions: [code](docs/conventions/code-conventions.md) · [git](docs/conventions/git-conventions.md)

## Deploy

Docker behind an existing Caddy: [`deploy/docker/`](deploy/docker/README.md).

## Development

```bash
cargo test --workspace
cargo fmt --check && cargo clippy --all-targets -- -D warnings
cargo run -p qqs-relay -- --config config/relay.example.toml   # see --help
deploy/bench/run.sh                                            # Docker benchmark matrix
```

Web client (`web/`, Node ≥ 24, pnpm from `packageManager`):

```bash
cd web
pnpm install --frozen-lockfile
pnpm wasm                                 # builds the SPAKE2 WASM (needs Rust + wasm-bindgen-cli)
pnpm dev                                   # http://localhost:5173, relay at QQS_DEV_RELAY (default https://localhost:8443)
pnpm lint && pnpm typecheck && pnpm test && pnpm build
```

To try the app locally, copy `config/relay.example.toml` into the git-ignored `local/` folder, set `ws_listen` and `wt_listen` to `127.0.0.1:8443`, `state_dir` to a writable folder and `allowed_origins` to `["http://localhost:5173"]`, then start the relay with `--config <that file> --dev-self-signed` next to `pnpm dev`. Browsers allow the crypto and storage the app needs only on `localhost` or HTTPS, so a phone needs the app served over HTTPS.

## License

© 2026 Kei Bui. All rights reserved.

No license is granted yet: the source is public to read, but it may not be used, copied, modified or distributed, and no builds or services may be released from it, without written permission. An open-source license is planned for later.
