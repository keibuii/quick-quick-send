# Benchmark 2026-12-18 — Điều tiết egress trên Mac (Giai đoạn 1)

Kiểm tra token bucket `[bandwidth]` ([07-limits-and-quota](../../design/07-limits-and-quota.md#kiểm-tra-ở-nhiều-lớp)) bằng `qqs-loadtest`, relay chạy bản benchmark (không `--config`) với cờ `--global-egress-mbit` / `--room-egress-mbit`.

## Môi trường
* Apple M1, chạy trực tiếp trên macOS (không Docker), bản `--release`, relay và loadtest cùng máy qua `127.0.0.1`. Không ghim CPU: số liệu chỉ để kiểm tra **hình dạng** của điều tiết (trần, chia đều, không rớt dữ liệu), không thay benchmark 1 CPU của [2026-12-17](2026-12-17-docker-mac.md).
* Chunk 1 MiB, hàng đợi 4 MiB cho mỗi người nhận, `lag_timeout` 2 s, 3 người nhận mỗi phòng, transport WebSocket (trừ dòng ghi WT).
* Tốc độ mỗi người nhận tính từ lúc bắt đầu chạy (gồm cả thời gian vào phòng), nên hơi thấp hơn tốc độ điều tiết thật.

## Kết quả

| Cấu hình | Phòng × người nhận | File | Mbit/s mỗi người nhận (min / tb) | Egress ước tính | Chunk thiếu |
| :--- | :--- | :--- | :--- | :--- | :--- |
| Không điều tiết | 1 × 3 | 128 MiB | 8381 / 8406 | — | 0 |
| Không điều tiết | 4 × 3 | 64 MiB | 2095 / 2273 | — | 0 |
| 400 / 200 Mbit/s | 1 × 3 | 32 MiB | 66,7 / 66,7 | 200 Mbit/s (trần phòng) | 0 |
| 400 / 200 Mbit/s | 2 × 3 | 32 MiB | 62,5 / 62,5 | 2 × 188 Mbit/s | 0 |
| 400 / 200 Mbit/s | 4 × 3 | 32 MiB | 32,0 / 32,0 | 4 × 96 Mbit/s | 0 |
| 400 / 200 Mbit/s, WT | 2 × 3 | 32 MiB | 45,7 / 45,8 | bị giới hạn bởi WT trên Mac | 0 |

## Nhận xét
* Một phòng không vượt `room_egress_max`; nhiều phòng chia đều `global_egress` theo byte (4 phòng × ~96 Mbit/s ≈ 384 Mbit/s, phần thiếu so với 400 là thời gian vào phòng).
* Điều tiết chỉ làm chậm chủ file (actor của phòng chờ trước khi fan-out, hàng lệnh đầy và chặn ngược transport của chủ file): không người nhận nào bị đánh dấu tụt lại, không thiếu chunk.
* Khi không cấu hình điều tiết, đường dữ liệu không đổi (bộ điều tiết trả về ngay, không đếm phòng).
