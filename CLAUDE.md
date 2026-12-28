# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project state

QuickQuickSend is a PWA + Rust relay for sending files byte-for-byte from 1 host to up to 5 receivers, end-to-end encrypted, over WebSocket; WebTransport exists in the relay but is deferred and off by default (`transport.wt_mode = "off"`, ADR-0009, ADR-0011). Phase 0 (spec, spikes, benchmark) and Phase 1 (core relay over WebSocket) are **done**; every Phase 2 task (PWA, pairing, E2EE, file transfer) is built, `v0.1.0` release candidates are published and run in production with Docker behind Caddy, and what is left is listed in the roadmap. Current state: the Cargo workspace has `crates/qqs-protocol` (codec + `protocol/test-vectors/frames.json`), `crates/qqs-relay` (with `--config`: `relay.toml`, TLS, `Origin` checks, REST `limits`/`rooms`, `host_token`, `/healthz`, `/metrics`, plus the data path: transports, room actor, fan-out, lagging; approval gating, kick/lock, `session_token` reconnect, room timers, invites, `send_policy`, per-room file limits, per-IP quotas, rate limits, the egress budget and egress pacing; without `--config` it runs as the benchmark build) and `crates/qqs-loadtest` (library + binary: simulated owner/receivers with REST room creation, SHA-256 checks and `RESUME_REQUEST`; used by the relay's end-to-end tests in `crates/qqs-relay/src/e2e/` and by the benchmark `deploy/bench/run.sh`) and `crates/qqs-crypto-wasm` (SPAKE2 + key schedule, `protocol/test-vectors/crypto/`); `web/` has the Vite + React + TypeScript scaffold (lint with layer boundaries, Vitest, PWA, i18n) `src/core/protocol` (TS codec passing `protocol/test-vectors/frames.json`) and `src/core/crypto` (SPAKE2 via WASM, Web Crypto key schedule, SAS, `KEY_WRAP`, `MANIFEST`, chunk and `FILE_DONE` encryption, passing `protocol/test-vectors/crypto/`) and `src/core/transfer` (SenderEngine / ReceiverEngine behind `FramePort` / `ChunkStore` / `ChunkSource` interfaces, tested end to end with an in-memory relay) `src/core/storage` (OPFS chunk files, IndexedDB sessions/transfers, retention, zip) `src/core/transport` (WebSocket with backpressure, reconnect with backoff, keepalive) and `src/core/session` (`HostSession` / `MemberSession`: PAKE pairing, REST client, join/rejoin, host approval, file offers and transfer in both directions, resume after reconnect and reload); and `src/core/client` (typed commands/events between the UI's `SessionClient` and the worker's `SessionService`), run by `src/workers/transfer.worker.ts`; and the UI (`src/app`, `src/features/{home,join,settings,host,member,send,receive,room}`, `src/ui`, locales `vi` + `en`), tested in headless Chromium and by hand on an iPhone and an Android phone (browsers, the installed PWA, and the in-app browsers of Zalo / Messenger). See `docs/plan/roadmap.md` before starting work. The repo is public on GitHub (`keibuii/quick-quick-send`): every change goes branch → PR → squash merge on GitHub, never a direct push to `main`.

The docs in `docs/` are the source of truth (written in Vietnamese). `docs/plan/master-plan.md` is the original consolidated plan and is historical only; topic docs win on conflict.

## Commands

```bash
# Rust workspace (crates/)
cargo test --workspace
cargo test -p qqs-protocol <test_name>         # single test
python3 scripts/gen-frame-vectors.py           # regenerate frame vectors (never edit frames.json by hand)
uv run scripts/gen-crypto-vectors.py           # regenerate crypto vectors (same rule; needs uv for AES-GCM)
cargo build --release -p qqs-crypto-wasm --target wasm32-unknown-unknown && \
  wasm-bindgen --target web --out-dir <dir> target/wasm32-unknown-unknown/release/qqs_crypto_wasm.wasm
python3 scripts/check-doc-links.py             # check relative links/anchors in docs
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo deny check && cargo audit
cargo run -p qqs-relay -- --config config/relay.example.toml --dev-self-signed   # relay from relay.toml; without --config: benchmark build (--help)
deploy/docker/qqs.sh help                      # run in production: Docker behind an existing Caddy
deploy/bench/run.sh                            # Docker benchmark matrix (relay pinned to 1 CPU)
deploy/bench/rooms.sh                          # 20 rooms × 5 receivers on the --config relay, with an abrupt disconnect

# Web (web/, pnpm)
pnpm install && pnpm wasm && pnpm dev           # proxies /api and /v1/ws to QQS_DEV_RELAY (default https://localhost:8443); `pnpm wasm` builds SPAKE2 into src/core/crypto/wasm/ (git-ignored)
pnpm lint && pnpm typecheck && pnpm test
pnpm vitest run src/core/transfer/chunker.test.ts   # single test file
```

Toolchain: stable Rust, edition 2024, targets `aarch64-unknown-linux-gnu` (production relay) and `wasm32-unknown-unknown` (`qqs-crypto-wasm`) — see `rust-toolchain.toml`.

## Architecture (big picture)

- **crates/qqs-protocol** — 12-byte frame header (`version | msg_type | flags | reserved | length u32 | peer_id u32`), message types, codec, validation. Library, no tokio dependency. Spec: `docs/design/03-wire-protocol.md`; REST API, endpoints and step-by-step send/receive flow: `docs/design/09-api-and-data-flow.md`.
- **crates/qqs-relay** — WT (UDP 443) + WS (TCP 443, axum) listeners feeding a **per-room actor** (one tokio task owns all room state; `DashMap` is only a `room_code → handle` lookup). Fans out `DATA_CHUNK` to subscribed receivers via per-receiver byte-bounded queues; a receiver that has held back the file owner ~2 s in total (decaying hold debt, only while others keep up) is marked *lagging* and skipped, then catches up via `RESUME_REQUEST`. `QuotaManager` (per IP) and `BudgetManager` (daily/monthly egress, persisted to disk) enforce `docs/design/07-limits-and-quota.md`. Design: `docs/design/05-relay-server.md`.
- **crates/qqs-crypto-wasm** — SPAKE2 (`spake2` 0.4, Ed25519) compiled to WASM for the browser (only `Pake` is exported; the browser does HKDF/HMAC/SAS with Web Crypto), plus a Rust key schedule used by tests/loadtest.
- **crates/qqs-loadtest** — simulated host/receivers for integration tests and benchmarks.
- **web/** — `features/` (send, receive, room) → `core/` (protocol, transport, crypto, transfer, storage; must not import React) → `lib/`. Heavy work (AES-GCM, SHA-256 via `hash-wasm`, OPFS writes) runs in `workers/transfer.worker`. Design: `docs/design/06-web-client.md`.
- **protocol/test-vectors/** — JSON vectors shared by the Rust and TS codecs/crypto; both must pass the same vectors.

Key invariants that span multiple files:
- **The relay is untrusted.** It may see `file_id`, sizes, chunk counts, accept/reject and ACKs (plaintext), but never file contents, names, MIME or hashes. Pairing uses SPAKE2 with a PIN/QR secret that never reaches the relay; each file has a random `file_key` that is encrypted once and wrapped per receiver (`KEY_WRAP`). Exact KDF labels, nonces and AAD are in `docs/security/crypto-spec.md`; never improvise crypto.
- **Rooms are mesh-ready but policy-gated.** Every file has an owner (`owner_peer`) and `targets`; client → relay `peer_id` is the destination (`0` = relay or broadcast to the file's subscribers), relay → client `peer_id` is the source, and file feedback (`FILE_ACCEPT`, `CHUNK_ACK`, `RESUME_REQUEST`, ...) always routes to the file owner. A target is subscribed only after the relay forwards the owner's `KEY_WRAP`. The relay enforces the room's `send_policy` in one pure module (`policy.rs`): MVP default `host_and_members` (host ↔ members, members may only target the host); `mesh` is reserved for later (`IDENTITY_KEY`/`ROSTER`, `wrap_alg = 0x02`) and must stay possible without changing the wire format (ADR-0007).
- **Joining:** shared room code (PIN / QR secret) or single-use per-person invites (`invite_id` known to relay, `invite_secret` only in the URL fragment, `INVITE_UPDATE`); the host approves with a 4-emoji SAS (ADR-0008).
- **Resume state lives on clients** (OPFS chunks + IndexedDB bitmap/keys); the relay keeps only rooms, subscriptions and counters in RAM, plus a disconnect grace period.
- **All limits come from config** (`config/relay.example.toml`; real `relay.toml` is never committed; env override `QQS_<SECTION>__<KEY>`) or, on the web side, from `limits` in `ROOM_JOINED` — never hard-code them.
- Target host is Oracle Cloud A1, 1 OCPU / 6 GB, 10 TB/month egress for the whole account: fan-out must be zero-copy (`bytes::Bytes`), actors must never `await` network I/O, and every channel must be bounded.

## Rules for changes

- **Protocol or crypto changes go in one PR** that updates the spec doc, `protocol/test-vectors`, the Rust codec **and** the TS codec; incompatible changes bump the header `version` and use a `!` commit (`docs/conventions/code-conventions.md` §6).
- Behaviour/limit changes must update the matching doc in the same PR; new or reversed architectural decisions get an ADR in `docs/adr/`.
- Rust: `#![forbid(unsafe_code)]`, `thiserror` in libs / `anyhow` only at binary edges, no `unwrap()` outside tests, no guards held across `.await`. TS: strict mode, no `any`, network data validated before use, exhaustive `switch` on message unions.
- Never log PIN/secret, keys, `session_token`, file names or raw IPs.
- Language: code, identifiers and commit messages in English; docs and UI strings in Vietnamese.

## Git

Trunk-based, protected `main`, squash merge only. Conventional Commits with scopes `protocol | relay | crypto | web | loadtest | deploy | docs | ci` (e.g. `feat(relay): ...`). Branch prefixes `feat/ fix/ refactor/ perf/ docs/ test/ chore/ spike/`. Never add a `Claude-Session:` trailer or claude.ai session link; `Co-Authored-By:` is fine. Details: `docs/conventions/git-conventions.md`.
