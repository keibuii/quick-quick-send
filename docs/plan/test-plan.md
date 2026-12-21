# Kế hoạch Kiểm thử

> Trạng thái: **Draft v0.1** · Liên quan: [roadmap](roadmap.md), [threat-model](../security/threat-model.md)

## 1. Các tầng kiểm thử

| Tầng | Công cụ | Phạm vi | Chạy khi |
| :--- | :--- | :--- | :--- |
| Unit (Rust) | `cargo test` | codec, `RoomState`, fan-out, quota, budget | Mỗi PR |
| Unit (TS) | Vitest | protocol, crypto, chunker, bitmap, transport adapter (mock) | Mỗi PR |
| Test vectors | Rust + TS | `protocol/test-vectors/**` | Mỗi PR |
| Integration | `qqs-relay` + `qqs-loadtest` | Kịch bản phòng nhiều người, quota, reconnect | Mỗi PR (rút gọn), nightly (đầy đủ) |
| E2E trình duyệt | Playwright (Chromium, WebKit, Firefox) | Luồng gửi / nhận thật qua relay local | Trước merge vào `main` |
| Thiết bị thật | Thủ công | iOS Safari / PWA, Android Chrome, desktop | Trước mỗi release |
| Load / benchmark | `qqs-loadtest`, `iperf3` | Throughput, CPU, RAM | Giai đoạn 0, 4 và khi đổi transport |

## 2. Benchmark hạ tầng (Giai đoạn 0)

**Môi trường:** Oracle A1 1 OCPU / 6 GB, region Singapore; client ở Việt Nam (Wi-Fi cáp quang, 4G) + client trên VPS staging (mạng nội bộ).

| # | Bài đo | Ghi lại |
| :--- | :--- | :--- |
| B1 | `iperf3` TCP & UDP từ VN → VPS, giờ thường và 20–23h | Mbit/s, loss, RTT |
| B2 | Relay WS: 1 host → 1 / 5 người nhận, file 1 GB | throughput ra, CPU %, RAM |
| B3 | Relay WT: như B2 | như B2 |
| B4 | 20 phòng đồng thời (host giả lập 30 Mbit/s, 1–2 người nhận) | tổng egress, CPU, p99 độ trễ frame điều khiển |
| B5 | Sau khi bật GSO / sysctl / BBR | so sánh với B2–B4 |

**Đầu ra:** bảng kết quả trong `docs/plan/benchmarks/YYYY-MM-DD.md`, cập nhật `global_egress`, `max_receivers`, `max_active_transfer_rooms` và ADR chọn transport ưu tiên.

## 3. Checklist trước Release

**Toàn vẹn dữ liệu**
- [ ] SHA-256, dung lượng byte và EXIF giống hệt giữa file gốc và file nhận ở **mọi** người nhận (JPEG / HEIC / RAW, video, file nén).
- [ ] Chunk bị sửa 1 bit → AES-GCM phát hiện, chunk được yêu cầu gửi lại.

**Phòng nhiều người**
- [ ] 1 host → 5 người nhận: host chỉ upload mỗi chunk một lần.
- [ ] Người reject file không nhận được byte nào của file đó.
- [ ] Người nhận mạng chậm (1 Mbit/s) không làm chậm người khác; vẫn nhận đủ file.
- [ ] Người vào phòng khi file đã truyền 70% vẫn nhận đủ.
- [ ] Kick giữa chừng → ngừng nhận ngay, không nhận `file_key` mới; file do người bị kick làm chủ bị hủy.
- [ ] Thành viên gửi ngược cho host: host được hỏi Nhận / Từ chối; từ chối → không nhận byte nào; nhận → hash khớp.
- [ ] Thành viên đặt `targets` khác `[1]` (`host_and_members`) → `POLICY_VIOLATION`; `send_policy = host_only` → thành viên không gửi được.
- [ ] Host đang gửi + 1 thành viên gửi ngược cùng lúc → cả hai hoàn tất; chủ file thứ 3 → `SERVER_BUSY` (`max_concurrent_senders = 2`).
- [ ] Lời mời riêng: vào được 1 lần, lần 2 → `INVITE_INVALID`; host thấy tên lời mời; tự duyệt hoạt động khi bật.
- [ ] Tắt mã chung → vào bằng PIN / link chung bị từ chối, lời mời vẫn vào được.
- [ ] Màn hình duyệt hiển thị SAS khớp với thiết bị; 2 thiết bị trùng tên tự khai được đánh dấu ⚠️.
- [ ] Người nhận rời không ảnh hưởng người khác; host vắng quá grace → `ROOM_CLOSED`.

**Giới hạn & quota**
- [ ] File vượt `max_file_size` bị chặn ngay trên UI.
- [ ] Client cố tình gửi vượt kích thước đã announce / `chunk_index` sai → `PROTOCOL_VIOLATION`.
- [ ] Vượt quota phòng / IP → đúng mã lỗi, kèm `retry_after`.
- [ ] Egress đạt 80% → chế độ tiết kiệm; 100% → `BUDGET_EXHAUSTED`, phòng đang truyền chạy xong.
- [ ] Restart relay → bộ đếm egress ngày / tháng được nạp lại đúng.
- [ ] Nhiều phòng đồng thời → tổng egress ≤ `global_egress`, chia công bằng.
- [ ] Người nhận thiếu dung lượng → tự `FILE_REJECT`.

**Transport**
- [ ] Chặn UDP → dùng WS ngay, không chờ lâu.
- [ ] Host và người nhận khác transport (WT ↔ WS).
- [ ] `tc netem` 5% loss, 300 ms RTT vẫn hoàn tất.

**Resume**
- [ ] Ngắt kết nối giữa chừng với file 500 MB – 2 GB → chỉ gửi lại phần thiếu.
- [ ] Đổi Wi-Fi ↔ 4G/5G khi đang truyền (cả host và người nhận).
- [ ] Người nhận reload → tiếp tục từ OPFS / IndexedDB.
- [ ] Host reload → chọn lại file → tiếp tục; chọn sai file → bị phát hiện.

**Bảo mật** (đối chiếu [threat-model](../security/threat-model.md))
- [ ] Relay không đọc được nội dung, tên file, hash (kiểm tra bằng relay ghi lại toàn bộ frame).
- [ ] 3 lần PAKE thất bại → phòng khóa, host được cảnh báo, phòng đang truyền không ảnh hưởng.
- [ ] Người chưa được duyệt không nhận `MANIFEST` / `KEY_WRAP`.
- [ ] Dò `room_code` hàng loạt bị rate limit.
- [ ] `JOIN_ROOM(role=host)` thiếu / sai `host_token` bị từ chối.
- [ ] Request / kết nối có `Origin` lạ bị từ chối (`ORIGIN_NOT_ALLOWED`).
- [ ] Phát lại / tráo chunk bị phát hiện.
- [ ] Frame `length` vượt giới hạn → bị từ chối, không tốn bộ nhớ.
- [ ] Log production không chứa IP thô, token, tên file.

**Hiệu năng & tài nguyên**
- [x] 20 phòng đang truyền × 5 người nhận: RAM trong `global_buffer`, không rò rỉ khi peer ngắt đột ngột. *Đạt trên Mac: [2026-12-21](benchmarks/2026-12-21-load-20x5-mac.md); đo lại trên Oracle A1.*
- [ ] Bộ nhớ trình duyệt ổn định khi gửi / nhận file 2 GB trên mobile.
- [ ] Hết quota OPFS → báo lỗi trước khi bắt đầu nhận.

**Đa nền tảng & hạ tầng**
- [ ] Android / Chrome, iOS / Safari (trình duyệt & PWA), Windows / macOS (Chrome, Safari, Firefox), kể cả host là iPhone.
- [ ] `443/TCP` và `443/UDP` mở; TLS hoạt động cho HTTP/3 và WS; gia hạn cert không gián đoạn.
