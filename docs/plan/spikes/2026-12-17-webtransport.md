# Spike 0.3 — WebTransport trên trình duyệt & thiết bị thật

> Trạng thái: **Xong phần thiết bị di động; còn thiếu Safari / Firefox trên Mac** · Code: nhánh `spike/wtransport-browsers` (`spikes/wt-echo`, không merge) · Liên quan: [ADR-0002](../../adr/0002-webtransport-primary-websocket-fallback.md), [roadmap 0.3](../roadmap.md#giai-đoạn-0--đặc-tả-spike--benchmark-57-ngày)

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
| iPhone · Safari 27.3 (iOS 18.7) | `https://<LAN>:8443` | ✅ 154 ms | 8 ms | 66 / 288 | ✅ 50 ms | 255 / 284 | Wi-Fi nhà; `serverCertificateHashes` chạy |
| Android · Firefox 162 (Android 17) | `https://<LAN>:8443` | ✅ 206 ms | 8 ms | 187 / 128 | ✅ 140 ms | 105 / 234 | Wi-Fi nhà |
| Android · Chrome 159 (Android 10) | `https://<LAN>:8443` | ✅ 62 ms | 7 ms | 60 / 264 | ✅ 103 ms | 268 / 274 | Wi-Fi nhà |
| iPhone · Firefox 160 (WebKit nhúng) | `https://<LAN>:8443` | ✅ | ✅ (PING ok) | ❌ phiên chết khi tải lên | ✅ 201 ms | 238 / 247 | Xem bên dưới |
| macOS · Safari / Firefox | `https://<LAN>:8443` | | | | | | Chưa thử |

## Nhận xét ban đầu (chỉ từ loopback)
* Luồng đầy đủ chạy được: control trên bidi stream, `DATA_CHUNK` trên uni stream, codec `qqs-protocol` giải mã đúng ở server; codec JS tối giản trong trang thử đọc đúng frame từ server.
* Trên loopback, WT chậm hơn WS ~5–25 lần (~500 Mbit/s so với vài Gbit/s): chi phí QUIC (mã hóa + xử lý gói trong user space, ở cả Chrome lẫn server) lớn hơn TCP loopback. Số WS tải xuống 12 Gbit/s là ảo (dữ liệu nằm trong buffer). **Chưa kết luận được gì về mạng thật**; nhưng là tín hiệu cần đo kỹ CPU / byte của WT ở bài benchmark 0.5, vì relay chỉ có 1 core.

## Nhận xét từ thiết bị thật (Wi-Fi, mỗi trình duyệt 1 lần chạy)
* **iOS Safari hỗ trợ WebTransport, kể cả `serverCertificateHashes`.** Rủi ro chính của ADR-0002 ("iOS không có WT, phải dồn sang WS") không xảy ra. Android Firefox cũng chạy.
* Cả hai chạy trọn luồng `qqs-protocol` (PING, 32 MiB lên → `FILE_VERIFIED`, 32 MiB xuống).
* **WT không nhanh hơn WS** trên các lần đo này (iPhone tải lên WT 66 so với WS 255 Mbit/s; Firefox tải xuống WT 128 so với WS 234 Mbit/s). Số liệu 1 lần chạy nên nhiễu, nhưng cùng xu hướng với loopback: QUIC tốn CPU hơn. Chưa chốt WT làm mặc định trước khi benchmark 0.5 đo CPU relay.
* **WT tải lên chậm trên mọi trình duyệt di động dùng WebKit / Chrome** (Chrome Android 60, Safari iOS 66 Mbit/s so với WS ~260). Tải xuống WT bình thường. Chưa rõ do trang thử, server spike (flow-control) hay trình duyệt — tách bằng client Rust ở 0.5.
* **Firefox iOS (WebKit nhúng trong app — giống trình duyệt trong Zalo / Messenger / Facebook):** kết nối, mở stream, PING đều được; **ngay khi đẩy dữ liệu lên uni stream, cả phiên WT bị đóng với `WebTransportError`** (server: `not connected`). Lặp lại 2 lần. Lỗi xảy ra *sau* khi kết nối thành công.
* Lần thử đầu (3 mạng Wi-Fi khác) thất bại vì mạng chặn các máy trong cùng Wi-Fi (client isolation); Wi-Fi nhà thì được.

## Hệ quả cho thiết kế
1. Fallback sang WS **không chỉ khi kết nối thất bại**: client theo dõi `transport.closed` và tiến độ; phiên WT chết hoặc không tiến triển vài giây → kết nối lại bằng WS và resume (cơ chế resume đã có).
2. Ghi nhớ theo thiết bị: WT từng lỗi → lần sau dùng WS ngay.
3. Mọi thao tác ghi đang chờ phải bị hủy khi transport đóng (trang thử chưa làm nên treo tới hết thời gian chờ).
4. Đề xuất (chốt ở 0.6 sau benchmark): **WS là mặc định, WT chỉ bật khi đo được lợi ích** — đảo lại ADR-0002.

## Còn lại
* Safari và Firefox trên Mac — thử thêm khi tiện.
* Lấy lý do đóng phiên chi tiết (`WebTransportError.source` / `streamErrorCode` ở trình duyệt, lý do đóng QUIC ở server) nếu cần báo lỗi cho WebKit.
* Đo lặp lại nhiều lần + trên mạng thật (4G, Việt Nam → Singapore) khi relay chạy trên VPS (Giai đoạn 3).

## Kết luận
*Tạm thời:* WT dùng được trên iOS Safari, Android Firefox, Chrome desktop → giữ thiết kế đua WT / WS. Việc **WT có được ưu tiên hay không** (đua với WT đi trước ~300 ms như ADR-0002, hay chọn theo thông lượng) chờ kết quả benchmark 0.5; khi đó cập nhật ADR-0002.
