# Spike 0.3 — WebTransport trên trình duyệt & thiết bị thật

> Trạng thái: **Tạm dừng — chỉ có kết quả trên Mac** · Code: nhánh `spike/wtransport-browsers` (`spikes/wt-echo`, không merge) · Liên quan: [ADR-0002](../../adr/0002-webtransport-primary-websocket-fallback.md), [roadmap 0.3](../roadmap.md#giai-đoạn-0--đặc-tả-spike--benchmark-57-ngày)

## Câu hỏi cần trả lời
1. Trình duyệt / thiết bị nào kết nối được relay Rust (`wtransport` 0.7) qua WebTransport với cert tự ký + `serverCertificateHashes`?
2. Đường WebSocket dự phòng (`wss`, subprotocol `qqs.v1`) có chạy ở mọi nơi WT không chạy không?
3. Thông lượng WT so với WS trên cùng mạng LAN (chỉ để so sánh tương đối; benchmark thật ở 0.5).

## Cách thử
Server trên Mac (M1). Trang thử gửi frame `qqs-protocol` thật: 10 × `PING` (RTT trung vị), 32 MiB tải lên (`FILE_ANNOUNCE` → `DATA_CHUNK` 1 MiB → `FILE_VERIFIED`), 32 MiB tải xuống (`RESUME_REQUEST` → `DATA_CHUNK`). Hướng dẫn chạy: `spikes/wt-echo/README.md` trên nhánh spike.

## Kết quả

| Thiết bị / trình duyệt | Trang | WT kết nối | WT RTT | WT lên / xuống (Mbit/s) | WS kết nối | WS lên / xuống (Mbit/s) | Ghi chú |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| macOS · Chrome 159 | `http://localhost` | ✅ 20 ms | 0,3 ms | 534 / 485 | ✅ | 2 947 / 12 428 | Loopback, cùng máy |
| macOS · Safari | `https://<LAN>:8443` | | | | | | |
| macOS · Firefox | `https://<LAN>:8443` | | | | | | |
| iPhone · Safari | `https://<LAN>:8443` | | | | | | |
| Android · Chrome | `https://<LAN>:8443` | | | | | | |

## Nhận xét ban đầu (chỉ từ loopback)
* Luồng đầy đủ chạy được: control trên bidi stream, `DATA_CHUNK` trên uni stream, codec `qqs-protocol` giải mã đúng ở server; codec JS tối giản trong trang thử đọc đúng frame từ server.
* Trên loopback, WT chậm hơn WS ~5–25 lần (~500 Mbit/s so với vài Gbit/s): chi phí QUIC (mã hóa + xử lý gói trong user space, ở cả Chrome lẫn server) lớn hơn TCP loopback. Số WS tải xuống 12 Gbit/s là ảo (dữ liệu nằm trong buffer). **Chưa kết luận được gì về mạng thật**; nhưng là tín hiệu cần đo kỹ CPU / byte của WT ở bài benchmark 0.5, vì relay chỉ có 1 core.

## Vì sao chưa có kết quả điện thoại
Thử với 3 mạng Wi-Fi (2026-12-17): điện thoại **không tới được Mac** — log server không ghi nhận request nào từ điện thoại, chỉ có request từ chính Mac. Nguyên nhân là mạng chặn các máy trong cùng Wi-Fi nói chuyện với nhau (client isolation), không phải lỗi WebTransport. Bước này được **hoãn**.

## Kế hoạch thử lại
Thử trên thiết bị thật khi relay đã chạy trên VPS (Giai đoạn 3), với tên miền và chứng chỉ Let's Encrypt thật:
* Đúng cấu hình production nên kết quả có giá trị hơn; không phụ thuộc mạng LAN.
* Không cần `serverCertificateHashes` (chỉ dùng cho môi trường dev) → câu hỏi "Safari / iOS có hỗ trợ `serverCertificateHashes` không" chỉ còn ảnh hưởng tới việc dev cục bộ.
* Cách khác nếu cần sớm hơn: điện thoại và Mac cùng Tailscale, hoặc Mac kết nối vào hotspot của điện thoại.

Cho tới lúc đó, [ADR-0002](../../adr/0002-webtransport-primary-websocket-fallback.md) giữ nguyên: WebTransport ưu tiên, **WebSocket bắt buộc phải hoạt động đầy đủ** vì chưa xác nhận được WT trên iOS / Android.

## Kết luận
*(Điền sau khi có kết quả thiết bị thật: transport mặc định, các trường hợp cần ép WS, cập nhật ADR-0002.)*
