# ADR-0011: Hoãn WebTransport

* **Trạng thái:** Accepted
* **Ngày:** 2026-12-21
* **Bổ sung cho:** [ADR-0009](0009-websocket-default-webtransport-opt-in.md)

## Bối cảnh

ADR-0009 chọn WS làm mặc định và WT bật có điều kiện, với `wt_mode = "opt_in"` khi ra mắt. Từ đó tới nay:

* WS đã đủ dùng: 20 phòng × 5 người nhận chạy ổn trên Mac ([load test](../plan/benchmarks/2026-12-21-load-20x5-mac.md)), có resume, reconnect, keepalive, điều tiết egress. Lợi thế của WT chỉ thấy ở mạng mất gói nhiều và chưa đo trên 4G thật.
* Rà soát bảo mật trước release thấy listener WT của relay chưa sẵn sàng ra Internet:
  * mỗi uni stream client mở có một task đọc riêng, không bị hủy khi session kết thúc; một client mở nhiều stream gửi dở rồi kết nối lại liên tục sẽ làm bộ nhớ tăng mãi, ngoài `max_connections` và `global_buffer`;
  * `transport.quic.receive_window` / `send_window` có trong config nhưng chưa được áp dụng (dùng mặc định của quinn), số uni stream đồng thời cũng theo mặc định (100).
* Client web chưa có `WebTransportConn` ([roadmap](../plan/roadmap.md) Giai đoạn 3).

## Quyết định

1. Hoãn WT. `transport.wt_mode` mặc định là `"off"` trong `config/relay.example.toml`: relay không mở cổng UDP, REST trả `wt_mode = "off"` và không có `endpoints.wt`, client chỉ dùng WS.
2. Giữ code WT trong relay (và trong bản benchmark) để phát triển tiếp; wire format không đổi, ADR-0009 vẫn là hướng đi khi bật lại.
3. Chỉ bật lại `wt_mode` khác `"off"` sau khi:
   * task đọc của từng uni stream bị hủy cùng session;
   * áp `receive_window` / `send_window`, giới hạn số uni stream đồng thời (1–4) và chỉ nhận uni stream sau `ROOM_JOINED`;
   * có test cho các điều trên, và đo WS/WT trên 4G thật như ADR-0009 yêu cầu.

## Hệ quả

* + Bề mặt tấn công nhỏ hơn: chỉ TCP 443; lỗi của listener WT không với tới được khi chạy thật.
* + Giai đoạn 2–3 tập trung vào một transport.
* - Mạng mất gói nhiều chưa có đường QUIC.
* - Code WT nằm im có thể cũ dần; mỗi lần bật lại phải chạy lại test và đo.
