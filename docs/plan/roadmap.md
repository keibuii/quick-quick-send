# Lộ trình triển khai (Roadmap)

> Trạng thái: **Draft v0.1** · Ước tính tổng: **8–12 tuần** (1 người, part-time sẽ lâu hơn) · Cập nhật mỗi khi kết thúc một giai đoạn.

| Giai đoạn | Nội dung | Thời lượng | Mốc phát hành |
| :--- | :--- | :--- | :--- |
| 0 | Đặc tả & spike & benchmark | 3–5 ngày | — |
| 1 | Core relay (WebSocket) | 2,5–3,5 tuần | `relay-v0.1.0` |
| 2 | PWA + ghép đôi + E2EE + truyền file | 2,5–3,5 tuần | `web-v0.1.0` (alpha nội bộ) |
| 3 | WebTransport + bù chunk / resume + deploy Oracle | 1–2 tuần | `v0.2.0` (beta) |
| 4 | Hardening & UX mobile | 1–2 tuần | `v1.0.0` (MVP) |

---

## Giai đoạn 0 — Đặc tả, Spike & Benchmark (3–5 ngày)

**Việc**
- [ ] Chốt [03-wire-protocol](../design/03-wire-protocol.md), [02-room-model](../design/02-room-model.md), [crypto-spec](../security/crypto-spec.md), [07-limits-and-quota](../design/07-limits-and-quota.md).
- [ ] Viết bộ `protocol/test-vectors` đầu tiên (header, mỗi `msg_type` 1 vector).
- [ ] Spike `wtransport`: echo server, kết nối từ Chrome / Safari / Firefox (dev cert bằng `serverCertificateHashes`).
- [ ] Spike `spake2` → WASM chạy trên iOS Safari, Android Chrome.
- [ ] Kiểm chứng picker ảnh iOS / Android: HEIC, EXIF, GPS có bị đổi không.
- [ ] Benchmark Oracle A1 (1 OCPU / 6 GB) theo [test-plan §2](test-plan.md#2-benchmark-hạ-tầng-giai-đoạn-0).

**Tiêu chí hoàn thành:** tài liệu thiết kế ở trạng thái *Accepted*; có số liệu benchmark và đã cập nhật `config/relay.example.toml`; quyết định transport ưu tiên được ghi vào ADR.

## Giai đoạn 1 — Core Relay (WebSocket) (2,5–3,5 tuần)

**Việc**
- [ ] Cargo workspace, CI (fmt, clippy, test, audit, deny).
- [ ] `qqs-protocol`: header 12 byte, `MsgType`, codec, validate, chạy test vectors.
- [ ] `qqs-relay`: config (`relay.toml`), axum WS + `POST /rooms`, `/healthz`, `/metrics`.
- [ ] Room registry + room actor: peers, duyệt / kick / khóa, `session_token`, TTL, grace.
- [ ] Lời mời (`INVITE_UPDATE`, `shared_code`), `send_policy` (`policy.rs`), bảng file (`owner_peer`, `targets`), `max_concurrent_senders`.
- [ ] Subscriptions + fan-out, hàng đợi theo người nhận, chính sách tụt lại.
- [ ] `QuotaManager`, `BudgetManager` (ghi đĩa), token bucket, rate limit.
- [ ] `qqs-loadtest`: client giả lập (host + N receiver, receiver chậm).
- [ ] Integration test các kịch bản phòng nhiều người.

**Tiêu chí hoàn thành:** 1 host + 5 receiver giả lập truyền file 1 GB qua WS, hash khớp; receiver chậm không làm chậm người khác; vượt giới hạn trả đúng mã lỗi; RAM nằm trong `global_buffer`.

## Giai đoạn 2 — PWA + Ghép đôi + E2EE + Truyền file (2,5–3,5 tuần)

**Việc**
- [ ] Khung `web/`: Vite + React + TS strict, ESLint / Prettier, Vitest, `vite-plugin-pwa`.
- [ ] `core/protocol` (TS) chạy chung test vectors với Rust.
- [ ] `core/crypto`: SPAKE2 (WASM), HKDF, `KEY_CONFIRM`, SAS, `KEY_WRAP`, mã hóa chunk — chạy test vectors crypto.
- [ ] `core/transfer` + `transfer.worker`: chunker, SenderEngine, ReceiverEngine, bitmap, SHA-256 streaming.
- [ ] `core/storage`: OPFS sync access handle, IndexedDB.
- [ ] `core/transport`: WebSocketConn (interface sẵn cho WT).
- [ ] UI host: chọn file, mã + QR, "Thêm người nhận" (lời mời riêng), danh sách thiết bị (SAS, duyệt / kick / khóa), tiến độ, file gửi tới (Nhận / Từ chối).
- [ ] UI thành viên: nhập mã / quét QR, chờ duyệt, chọn file, lưu file, "Gửi file cho host".

**Tiêu chí hoàn thành:** truyền thật giữa 2–5 trình duyệt (desktop + Android + iOS) qua WS, E2EE bật, hash khớp, EXIF giữ nguyên.

## Giai đoạn 3 — WebTransport, Resume & Deploy (1–2 tuần)

**Việc**
- [ ] `transport/wt.rs` trong relay; chuyển đổi WT ↔ WS.
- [ ] `WebTransportConn` + race WT/WS + ghi nhớ lựa chọn.
- [ ] `RESUME_REQUEST` theo khoảng; gửi lại ưu tiên thấp; reconnect bằng `session_token`; host chọn lại file.
- [ ] Deploy Oracle A1 theo [08-deployment](../design/08-deployment.md); TLS + nạp lại cert; giám sát + cảnh báo egress.

**Tiêu chí hoàn thành:** các mục **Transport** và **Resume** trong [test-plan](test-plan.md) pass trên môi trường production.

## Giai đoạn 4 — Hardening & UX Mobile (1–2 tuần)

**Việc**
- [ ] Wake Lock, cảnh báo chuyển app (iOS), thông báo lỗi cho từng mã lỗi.
- [ ] Load test 20 phòng × 5 người nhận; tinh chỉnh hàng đợi, giới hạn, quota.
- [ ] Rà soát bảo mật theo [security-guidelines §7](../security/security-guidelines.md#7-checklist-bảo-mật-trước-release).
- [ ] Tài liệu người dùng ngắn (cách gửi / nhận, giới hạn).

**Tiêu chí hoàn thành:** toàn bộ checklist trong [test-plan](test-plan.md) pass → phát hành `v1.0.0`.

---

## Rủi ro & phương án

| Rủi ro | Ảnh hưởng | Phương án |
| :--- | :--- | :--- |
| QUIC quá tốn CPU trên 1 OCPU | Tốc độ thấp hơn WS | Ưu tiên WS khi CPU cao; quyết định bằng benchmark (Giai đoạn 0) |
| Safari / iOS hỗ trợ WebTransport hạn chế | Không dùng được WT | WS fallback luôn đầy đủ tính năng |
| iOS tự chuyển HEIC → JPEG | Vi phạm "nguyên bản" | Hướng dẫn chọn qua Files; ghi rõ giới hạn |
| Oracle thu hồi / hết máy A1 | Gián đoạn dịch vụ | Nâng PAYG; deploy bằng script để chuyển VPS nhanh |
| Hết ngân sách egress | Tạm dừng dịch vụ | Chế độ tiết kiệm / tạm dừng; cảnh báo sớm 70% |
