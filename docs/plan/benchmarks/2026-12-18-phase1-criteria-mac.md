# Benchmark 2026-12-18 — Tiêu chí hoàn thành Giai đoạn 1 trên Mac

Kiểm tra [tiêu chí hoàn thành Giai đoạn 1](../roadmap.md#giai-đoạn-1--core-relay-websocket-2535-tuần) bằng `qqs-loadtest --api --verify` chạy trên relay bản thật (`--config config/relay.example.toml --dev-self-signed`).

## Môi trường
* Apple M1, macOS, bản `--release`, relay và loadtest cùng máy qua `127.0.0.1`, WebSocket.
* Config mẫu, chỉ đổi: địa chỉ lắng nghe, `state_dir`, `transport.wt_mode = "off"` và `bandwidth` (`global_egress = 8Gbit/s`, `room_egress_max = 4Gbit/s`). Với 200 Mbit/s mặc định, 5 GiB egress mất ~3,5 phút mà không chứng minh thêm điều gì.
* Phòng tạo bằng `POST /api/v1/rooms` (có `Origin`, `host_token`, duyệt từng người); chunk 1 MiB.
* `--verify`: mỗi chunk là dữ liệu giả ngẫu nhiên riêng; người nhận tính SHA-256 từng chunk, gộp theo thứ tự thành digest của file và so với digest chủ file gửi trong `FILE_DONE`, rồi trả `FILE_VERIFIED`.
* RAM: RSS lớn nhất của tiến trình relay, lấy mẫu mỗi 0,5 s bằng `ps`.

## Kết quả

| Kịch bản | Mbit/s mỗi người nhận | Chunk gửi bù | Thiếu / sai hash |
| :--- | :--- | :--- | :--- |
| 1 host → 5 người nhận, 1 GiB | 800 (= `room_egress_max` / 5) | 0 | 0 / 0 |
| 1 host (400 Mbit/s) → 5 người nhận, 1 người đọc 300 Mbit/s, 256 MiB | 4 người nhanh ~401, người chậm 300 | 56 (1 lần `RESUME_REQUEST`) | 0 / 0 |

* RSS lớn nhất của relay trong cả hai lần chạy: **146 MiB**, dưới `global_buffer` (2 GiB) rất xa.
* Người nhận chậm không kéo những người khác xuống: 4 người nhanh nhận đúng bằng tốc độ host gửi. Phần bị bỏ qua lúc người chậm tụt lại (56 chunk ≈ 22% file, trong `retransmit_allowance` 0,5) được chủ file gửi bù riêng sau `FILE_DONE`.
* Vượt giới hạn trả đúng mã lỗi: kiểm tra bằng integration test (`crates/qqs-relay/src/e2e/`) và test của actor / REST, không đo ở đây.
