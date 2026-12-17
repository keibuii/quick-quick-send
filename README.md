# QuicQuicSend

> *Gửi ảnh & file nguyên bản tốc độ QUIC.*

PWA cho phép **1 người gửi truyền ảnh, video, file cho nhiều người nhận** ở bất kỳ mạng / nền tảng nào, **giữ nguyên từng byte** của file gốc, **mã hóa đầu-cuối**, qua **Rust relay** dùng WebSocket làm mặc định và WebTransport (HTTP/3 + QUIC) khi mạng xấu.

**Trạng thái:** xong Giai đoạn 0 (đặc tả, spike, benchmark); tiếp theo Giai đoạn 1 — relay lõi qua WebSocket. Xem [roadmap](docs/plan/roadmap.md).

## Cấu trúc thư mục

```text
quic-quic-send/
├── crates/                      # Rust workspace
│   ├── qqs-protocol/            # framing 12 byte, MsgType, codec, validate (lib, không phụ thuộc tokio)
│   ├── qqs-relay/               # relay server (bin): WT + WS, room actor, fan-out, quota, budget
│   ├── qqs-crypto-wasm/         # SPAKE2 → WASM cho web
│   └── qqs-loadtest/            # client giả lập: integration test & benchmark
├── web/                         # PWA (Vite + React + TypeScript)
│   ├── public/
│   └── src/
│       ├── app/                 # entry, router, providers, service worker
│       ├── features/            # send/, receive/, room/
│       ├── core/                # protocol/, transport/, crypto/, transfer/, storage/ (không phụ thuộc React)
│       ├── workers/             # transfer.worker: crypto, hash, OPFS
│       ├── ui/                  # component dùng chung
│       └── lib/                 # tiện ích
├── protocol/
│   └── test-vectors/            # vector JSON dùng chung Rust & TS (protocol + crypto)
├── config/
│   └── relay.example.toml       # cấu hình mẫu cho Oracle A1 (1 OCPU / 6 GB)
├── deploy/
│   ├── docker/                  # Dockerfile build aarch64
│   ├── systemd/                 # unit file chạy relay
│   ├── sysctl/                  # tinh chỉnh UDP buffer, BBR
│   └── oracle/                  # mở firewall (Security List + iptables)
├── scripts/                     # script dev / release
├── docs/                        # tài liệu: design, security, plan, conventions, adr
└── .github/                     # CI workflows, PR template
```

## Tài liệu

Bắt đầu từ [docs/README.md](docs/README.md):
* Thiết kế: [kiến trúc](docs/design/01-architecture.md) · [wire protocol](docs/design/03-wire-protocol.md) · [giới hạn & quota](docs/design/07-limits-and-quota.md)
* Bảo mật: [threat model](docs/security/threat-model.md) · [crypto spec](docs/security/crypto-spec.md)
* Quy ước: [code](docs/conventions/code-conventions.md) · [git](docs/conventions/git-conventions.md)

## Phát triển (sẽ bổ sung ở Giai đoạn 1)

```bash
# Relay
cargo test --workspace
cargo run -p qqs-relay -- --config config/relay.example.toml

# Web
cd web && pnpm install && pnpm dev
```
