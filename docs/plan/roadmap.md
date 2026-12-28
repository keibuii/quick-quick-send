# Lộ trình triển khai (Roadmap)

> Trạng thái: **Draft v0.1** · Ước tính tổng: **8–12 tuần** (1 người, part-time sẽ lâu hơn) · Cập nhật mỗi khi kết thúc một giai đoạn.
>
> **Hiện tại (2026-12-28):** xong Giai đoạn 0–1 và mọi việc của Giai đoạn 2; đã phát hành các bản thử tới `v0.1.0-rc.9`, đang chạy thật bằng Docker sau Caddy. Còn lại trước `v0.1.0`: chốt tiêu chí hoàn thành Giai đoạn 2. Sau đó: đo trên máy chủ mục tiêu, cảnh báo egress, rà soát bảo mật (Giai đoạn 3–4).

| Giai đoạn | Nội dung | Thời lượng | Mốc phát hành |
| :--- | :--- | :--- | :--- |
| 0 | Đặc tả & spike & benchmark | 5–7 ngày | — |
| 1 | Core relay (WebSocket) | 2,5–3,5 tuần | (không phát hành riêng) |
| 2 | PWA + ghép đôi + E2EE + truyền file | 2,5–3,5 tuần | `v0.1.0` (alpha nội bộ) |
| 3 | Resume + deploy Oracle (WebTransport hoãn) | 1–2 tuần | `v0.2.0` (beta) |
| 4 | Hardening & UX mobile | 1–2 tuần | `v1.0.0` (MVP) |

---

## Giai đoạn 0 — Đặc tả, Spike & Benchmark (5–7 ngày)

> Repo công khai trên GitHub; mọi thay đổi đi theo nhánh → PR → squash merge vào `main` như [git-conventions](../conventions/git-conventions.md).

**0.1 Hạ tầng repo**
- [x] Repo GitHub (public, `keibuii/quick-quick-send`): ruleset bảo vệ `main` (chỉ qua PR, bắt buộc `ci-ok`, cấm xóa / force push), secret scanning + push protection, Dependabot security updates, nhãn. `.github/dependabot.yml`: Cargo, pnpm, GitHub Actions, gộp minor/patch mỗi tuần. Chưa tạo milestone.

**0.2 Nền protocol**
- [x] Cargo workspace + crate `qqs-protocol`: header 12 byte, `MsgType`, encode / decode, kiểm tra header, layout `DATA_CHUNK`.
- [x] Bộ `protocol/test-vectors` đầu tiên (header, mỗi `msg_type` 1 vector, frame lỗi).
- [x] CI: fmt, clippy, test, `cargo deny`, kiểm tra link docs (`.github/workflows/ci.yml`, chạy trên mọi PR; `ci-ok` là status check bắt buộc).

**0.3 Spike WebTransport**
- [x] Echo server `wtransport` + trang thử (dev cert bằng `serverCertificateHashes`); chạy được trên Chrome macOS ([kết quả](spikes/2026-12-17-webtransport.md)).
- [x] Thử trên điện thoại: iPhone Safari, Android Chrome / Firefox kết nối được WT (kể cả `serverCertificateHashes`) và WS; **Firefox iOS (WebKit nhúng) chết phiên WT khi tải lên**; WT tải lên chậm hơn WS ~1,5 lần trên Safari (con số ~4 lần ban đầu đo sai, đã sửa trong spike) ([kết quả](spikes/2026-12-17-webtransport.md)).
- [ ] Safari / Firefox trên Mac; đo lặp trên mạng thật khi relay lên VPS (Giai đoạn 3).

**0.4 Spike PAKE & ảnh**
- [x] `spake2` → WASM chạy trên iOS Safari, Android Chrome, Android Firefox, macOS Chrome; 2 bên ra cùng khóa và cùng SAS; Web Crypto khớp vector ([kết quả](spikes/2026-12-17-pake-and-photos.md)).
- [x] Kiểm chứng picker ảnh iOS / Android: iOS thư viện → JPEG, iOS Tệp → HEIC gốc; Android xoá GPS.

**0.5 Benchmark bằng Docker trên Mac**
- [x] Relay tối thiểu cho benchmark (WS + WT, fan-out N người nhận) + `qqs-loadtest`.
- [x] `deploy/bench/`: relay ghim 1 core, client ở core khác, `tc netem` (RTT 40 ms, mất 1%). VM Colima chỉ có 2 CPU / 2 GB nên relay giới hạn 1,5 GB RAM (relay dùng < 100 MB, không ảnh hưởng kết quả).
- [x] Đo theo [test-plan §2](test-plan.md#2-benchmark-hạ-tầng-giai-đoạn-0); kết quả ở [`benchmarks/2026-12-17-docker-mac.md`](benchmarks/2026-12-17-docker-mac.md). Core M1 nhanh hơn Oracle A1 → áp hệ số an toàn 0,5–0,6. Tóm tắt: WT tốn ~2× CPU/GB nhưng CPU dư ở tải dự kiến; mạng sạch WS nhanh hơn, mất 1% thì WT nhanh hơn 2–4×.
- [ ] *(Khi có VPS)* Chạy cùng image trên Oracle A1 ~10 phút để lấy hệ số quy đổi + `iperf3` từ Việt Nam.

**0.6 Chốt**
- [x] Cập nhật `config/relay.example.toml` (`transport.wt_mode`, `lag_timeout`), [ADR-0009](../adr/0009-websocket-default-webtransport-opt-in.md) thay ADR-0002, đổi tài liệu thiết kế sang *Accepted*. Tài liệu bảo mật (`docs/security/`) vẫn *Draft* tới khi có người thứ hai review ([crypto-spec](../security/crypto-spec.md)).

**Tiêu chí hoàn thành:** `qqs-protocol` qua toàn bộ test vectors, CI xanh; có bảng hỗ trợ WebTransport và kết quả PAKE / ảnh trên thiết bị thật; có số đo relay giới hạn 1 core (WS và WT); đã cập nhật ADR-0002, config và trạng thái tài liệu.

## Giai đoạn 1 — Core Relay (WebSocket) (2,5–3,5 tuần)

**Việc**
- [x] Cargo workspace, CI (fmt, clippy, test, audit, deny). *(Làm ở Giai đoạn 0.)*
- [x] `qqs-protocol`: header 12 byte, `MsgType`, codec, validate, chạy test vectors. *(Làm ở Giai đoạn 0.)*
- [x] `qqs-relay` config: `config.rs` đọc `relay.toml`, ghi đè `QQS_<SECTION>__<KEY>`, từ chối khóa lạ, kiểm tra ràng buộc chéo; `--config` cấp giới hạn cho đường dữ liệu hiện có.
- [x] `qqs-relay`: listener theo config (TLS từ file, `--dev-self-signed` khi dev), kiểm tra `Origin` + CORS, `GET /api/v1/limits`, `POST /api/v1/rooms` (mã 4 số, `host_token` bắt buộc khi host `JOIN_ROOM`, đóng phòng sau `idle_ttl`), `/healthz`, `/metrics` (chỉ `metrics_allow`). Không có `--config` thì chạy bản benchmark như cũ.
- [x] Room registry + room actor: peers, duyệt / kick / khóa, `session_token` + kết nối lại, `idle_ttl`, `max_room_lifetime`, `disconnect_grace`, tự khóa sau `max_pake_failures`, `ROOM_CLOSED`, `PING`/`PONG`.
- [x] Lời mời (`INVITE_UPDATE`, `shared_code`, `max_invites`), `send_policy` (`policy.rs`), bảng file (`owner_peer`, `targets`, định tuyến phản hồi về chủ file, `CANCEL`), giới hạn file / phòng (`max_file_size`, `max_files_per_room`, `max_room_upload`, `chunk_size`), `max_concurrent_senders`.
- [x] Subscriptions + fan-out, hàng đợi theo người nhận, chính sách tụt lại.
- [x] `QuotaManager` (theo IP / IPv6 `/64`: `max_open_rooms`, `daily_upload`, `daily_egress`), rate limit tạo / vào phòng, `BudgetManager` (egress ngày / tháng theo `budget.timezone`, chế độ tiết kiệm / tạm dừng, ghi `budget.json`), hạn mức phòng (`max_room_egress`, `retransmit_allowance`).
- [x] Token bucket điều tiết egress (`bandwidth.global_egress`, `room_egress_max`, chia đều giữa các phòng đang gửi), đo: [2026-12-18](benchmarks/2026-12-18-egress-pacing-mac.md).
- [x] `qqs-loadtest`: client giả lập (host + N receiver, receiver chậm), thành thư viện + binary: tạo phòng qua REST (`--api`), kiểm tra SHA-256 (`--verify`), bù chunk bằng `RESUME_REQUEST`.
- [x] Integration test các kịch bản phòng nhiều người (`crates/qqs-relay/src/e2e/`): 5 người nhận đúng từng byte, người nhận chậm, rớt mạng rồi vào lại bằng `session_token`, `ROOM_FULL`, `FILE_TOO_LARGE`.

**Tiêu chí hoàn thành:** 1 host + 5 receiver giả lập truyền file 1 GB qua WS, hash khớp; receiver chậm không làm chậm người khác; vượt giới hạn trả đúng mã lỗi; RAM nằm trong `global_buffer`. *Đạt: [2026-12-18](benchmarks/2026-12-18-phase1-criteria-mac.md).*

## Giai đoạn 2 — PWA + Ghép đôi + E2EE + Truyền file (2,5–3,5 tuần)

**Việc**
- [x] Khung `web/`: Vite + React + TS strict, ESLint / Prettier (ranh giới lớp), Vitest, `vite-plugin-pwa` (`prompt`, manifest + icon), i18n (`locales/vi.ts`), job `web` trong CI.
- [x] `core/protocol` (TS) chạy chung test vectors với Rust: header, frame (một lần + dạng luồng), bản tin nhị phân, bản tin JSON validate bằng schema (valibot), mã lỗi giải mã chung với Rust.
- [x] `core/crypto`: SPAKE2 (WASM), HKDF, `KEY_CONFIRM`, SAS, `KEY_WRAP`, `MANIFEST`, mã hóa chunk và `FILE_DONE` — chạy test vectors crypto (`pairing.json`, `file.json`); sinh PIN / secret / `invite_id`.
- [x] `core/transfer`: chunker, SenderEngine, ReceiverEngine, bitmap, bù chunk, SHA-256 streaming (`hash-wasm`); test đầu-cuối với relay giả trong bộ nhớ (mất chunk, nhận muộn, chunk hỏng, mất `FILE_DONE`, file rỗng, sai hash).
- [x] `core/storage`: OPFS sync access handle (`/{room}/{file_id}.part`), IndexedDB (`sessions`, `transfers`, `settings`), `storage_key` bọc `file_key` của chủ file, gộp ghi bitmap ~1 s, dọn dữ liệu hết hạn (khóa phòng 24 h, file dở 7 ngày).
- [x] `core/transport`: WebSocketConn (subprotocol `qqs.v1`, backpressure theo `bufferedAmount`), reconnect với backoff, keepalive `PING`; interface sẵn cho WT. Đã thử với relay thật: tạo phòng → `HELLO` → `JOIN_ROOM` → `PING`/`PONG`.
- [x] Phiên làm việc (`core/session`) + `transfer.worker`, nối mọi lớp lõi:
  - [x] `core/session/pairing`: ghép đôi PAKE phía host và thành viên (`PAKE_MSG` ⇄ `KEY_CONFIRM` ⇄ SAS), chọn mật khẩu theo `mode`, từ chối mã chung khi đã tắt / lời mời lạ.
  - [x] `core/session` — kết nối và thành viên: REST tạo phòng / `limits` (kiểm tra dữ liệu trả về), `HELLO` / `JOIN_ROOM` (vào lại bằng `session_token` sau khi rớt mạng; bị từ chối thì dừng hẳn), host ghép đôi → hiện SAS → duyệt / từ chối / kick (ghép đôi sai thì kick, lời mời lộ thì thu hồi), thành viên reconnect không phải ghép đôi lại.
  - [x] `core/session` — luồng file (`HostSession` / `MemberSession`): `FILE_ANNOUNCE` / `MANIFEST` / nhận–từ chối–hủy, `KEY_WRAP`, chờ mọi đích trả lời tối đa 30 s rồi phát live lần lượt từng file ("Gửi luôn" để bỏ chờ), gửi lại bản tin bị mất khi reconnect, lưu và resume sau reload ở cả hai phía. Đã thử với relay thật: host + 2 thành viên, 4 file (48 MB), ngắt một thành viên rồi host giữa chừng.
  - [x] `workers/transfer.worker` + `core/client`: chạy phiên ngoài main thread, lệnh / sự kiện có kiểu main ↔ worker, lời mời riêng, mỗi phòng chỉ mở ở một tab. Đã thử bằng Chromium với relay thật, bản build production có CSP: 3 file (404 MB), tắt ngang worker của người nhận giữa chừng rồi resume, hash khớp.
- [x] Relay: host vào lại phòng thì được báo lại toàn bộ thành viên (`ROOM_JOINED.members` + `PEER_JOINED` / `PEER_LEFT`), người đang chờ ghép đôi lại được.
- [x] Giao thức: `CLOSE_ROOM` (0x0B) để host đóng phòng ngay (`ROOM_CLOSED(closed_by_host)`), thay vì phòng treo hết `disconnect_grace`.
- [x] Host giới hạn số lần đoán PIN (10 lần chưa được xác nhận mỗi phòng), vì người đoán sai không bao giờ báo lại.
- [x] Giao thức: `LEAVE_ROOM` (0x0C) để thành viên trả chỗ ngay; thành viên biết khi host vắng mặt / quay lại.
- [x] UI host: tạo phòng, chọn file, mã + QR, "Thêm người nhận" (lời mời riêng), danh sách thiết bị (SAS, duyệt / kick / khóa), tiến độ, file gửi tới (Nhận / Từ chối).
- [x] UI thành viên: nhập mã / quét QR, chờ duyệt, chọn file, lưu file, "Gửi file cho host".
- [x] Lưu nhiều file ([06 §4](../design/06-web-client.md#4-luồng-màn-hình)): lưu từng file trên mọi máy, hoặc lưu hết một lần (iPhone qua bảng chia sẻ, máy khác bằng .zip), vì Brave và Firefox Android chỉ lưu file đầu tiên khi tải nhiều file một lúc. Đã thử trên máy thật.

**Tiêu chí hoàn thành:** truyền thật giữa 2–5 trình duyệt (desktop + Android + iOS) qua WS, E2EE bật, hash khớp, EXIF giữ nguyên.

## Giai đoạn 3 — WebTransport, Resume & Deploy (1–2 tuần)

**Việc**
- [ ] *(Hoãn, [ADR-0011](../adr/0011-defer-webtransport.md))* WebTransport. Trước khi bật lại `wt_mode`: hủy task đọc từng uni stream cùng session; áp `transport.quic.receive_window` / `send_window`; giới hạn số uni stream đồng thời và chỉ nhận uni stream sau `ROOM_JOINED`; một bộ đệm đọc cho cả kết nối.
- [ ] *(Hoãn)* `transport/wt.rs` trong relay; chuyển đổi WT ↔ WS; `transport.wt_mode`.
- [ ] *(Hoãn)* `WebTransportConn` theo [ADR-0009](../adr/0009-websocket-default-webtransport-opt-in.md) (WS mặc định, WT có điều kiện, không race) + ghi nhớ "WT hỏng".
- [ ] *(Hoãn)* Đo WS/WT bằng trình duyệt trên điện thoại qua 4G thật → tiêu chí cho `wt_mode = "auto"`.
- [x] `RESUME_REQUEST` theo khoảng; gửi lại ưu tiên thấp; reconnect bằng `session_token`; host chọn lại file. *(Làm ở Giai đoạn 2; đã thử trên iPhone và Android qua Wi-Fi: tắt ngang trình duyệt khi đang gửi / đang nhận rồi tiếp tục.)*
- [x] Bộ lệnh triển khai Docker sau Caddy ([`deploy/docker/`](../../deploy/docker/README.md)): cài đặt, start / stop, update có tự lùi bản, rollback.
- [x] Phát hành tự động: tag `v*` → image amd64 + arm64 trên `ghcr.io` + GitHub release kèm bộ cài; bản thử (`-rc.N`) tách khỏi `latest`.
- [x] Chạy thật sau Caddy có HTTPS (2026-12-28): gửi 30 MiB qua internet, SHA-256 khớp; `Origin` lạ bị từ chối.
- [ ] Deploy Oracle A1 theo [08-deployment](../design/08-deployment.md); TLS + nạp lại cert; giám sát + cảnh báo egress.
- [ ] Đo card mạng VPS bằng `iperf3`, chỉnh `global_egress` / `room_egress_max` theo [07](../design/07-limits-and-quota.md#vì-sao-trần-băng-thông-là-400--200-mbits).

**Tiêu chí hoàn thành:** các mục **Transport** và **Resume** trong [test-plan](test-plan.md) pass trên môi trường production.

## Giai đoạn 4 — Hardening & UX Mobile (1–2 tuần)

**Việc**
- [x] Wake Lock, cảnh báo chuyển app, thông báo lỗi bằng lời cho người dùng.
- [x] Thử giao diện bằng tay trên một iPhone và một máy Android qua Wi-Fi (2026-12-23): gửi / nhận, hủy gửi, rớt mạng, tắt ngang trình duyệt rồi tiếp tục. Các lỗi tìm thấy đã sửa trong PR #38.
- [x] Thử bằng tay trên máy thật: bản cài lên màn hình chính (PWA), Chrome Android, trình duyệt trong Zalo / Messenger, lưu nhiều file một lúc (2026-12-23).
- [ ] Load test 20 phòng × 5 người nhận; tinh chỉnh hàng đợi, giới hạn, quota. *Trên Mac đã đạt, kèm `per_room_inbound`: [2026-12-21](benchmarks/2026-12-21-load-20x5-mac.md); p99 độ trễ frame điều khiển 12 ms khi điều tiết, ~1 ms khi có người nhận chậm ([ADR-0010](../adr/0010-room-actor-never-waits-while-handling-a-command.md)); còn đo trên Oracle A1.*
- [ ] Nâng cả bộ RustCrypto lên `digest` 0.11 (`sha2` 0.11, `hmac` 0.13, `hkdf` 0.13) trong một PR khi có `spake2` 0.5 bản ổn định, chạy lại test vectors crypto; tới lúc đó Dependabot bỏ qua các bản major của chúng (`.github/dependabot.yml`), vẫn nhận bản vá bảo mật.
- [ ] Rà soát bảo mật theo [security-guidelines §7](../security/security-guidelines.md#7-checklist-bảo-mật-trước-release).
- [ ] Tài liệu người dùng ngắn (cách gửi / nhận, giới hạn).

**Tiêu chí hoàn thành:** toàn bộ checklist trong [test-plan](test-plan.md) pass → phát hành `v1.0.0`.

---

## Rủi ro & phương án

| Rủi ro | Ảnh hưởng | Phương án |
| :--- | :--- | :--- |
| QUIC tốn CPU trên 1 OCPU | Đã đo: ~2× CPU/GB so với WS, vẫn dư ở tải dự kiến | WS mặc định, WT có điều kiện (ADR-0009) |
| iOS WebKit: WT có lỗi stream, chậm hơn WS | Phiên WT chết | Không dùng WT trên iOS/WebKit; WS luôn đầy đủ tính năng |
| iOS tự chuyển HEIC → JPEG | Vi phạm "nguyên bản" | Hướng dẫn chọn qua Files; ghi rõ giới hạn |
| Oracle thu hồi / hết máy A1 | Gián đoạn dịch vụ | Nâng PAYG; deploy bằng script để chuyển VPS nhanh |
| Hết ngân sách egress | Tạm dừng dịch vụ | Chế độ tiết kiệm / tạm dừng; cảnh báo sớm 70% |
