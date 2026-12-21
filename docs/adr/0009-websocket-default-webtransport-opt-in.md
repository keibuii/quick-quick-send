# ADR-0009: WebSocket mặc định, WebTransport bật có điều kiện

* **Trạng thái:** Accepted
* **Ngày:** 2026-12-17
* **Thay thế:** [ADR-0002](0002-webtransport-primary-websocket-fallback.md)
* **Bổ sung bởi:** [ADR-0011](0011-defer-webtransport.md) (hoãn WT, `wt_mode = "off"` mặc định)

## Bối cảnh

ADR-0002 chọn WebTransport (WT) làm đường chính và chạy đua WT/WS, nhưng ghi rõ phải xem lại sau benchmark Giai đoạn 0. Số đo đã có:

* **Trình duyệt, Wi-Fi LAN** ([spike WT](../plan/spikes/2026-12-17-webtransport.md)): không lần nào WT nhanh hơn WS. Tải lên trên iPhone Safari: WT ~165–183 Mbit/s, WS ~255–275.
* **iOS WebKit** (Safari và mọi trình duyệt iOS): đóng (FIN) uni stream gửi làm chết cả phiên WT (`STREAM_STATE_ERROR`). Tránh được bằng cách giữ stream mở suốt phiên, nhưng cho thấy WT trên WebKit còn non.
* **Relay ghim 1 core** ([benchmark](../plan/benchmarks/2026-12-17-docker-mac.md)): WT tốn ~2× CPU/GB so với WS, nhưng ở tải dự kiến cả hai đều dư CPU (1,2 Gbit/s: WS 23%, WT 33% một core M1). Card mạng 1 Gbit/s và ngân sách egress chạm trước.
* **Mạng mất gói** (netem, RTT 40 ms): mất 1% → WT nhanh hơn WS **2–4×** (ổn định qua 4 lần đo); mất 0,1% → dao động quá lớn, chưa kết luận. Chưa có số đo trên 4G thật.

## Quyết định

1. **WS là transport mặc định và bắt buộc đầy đủ tính năng.** Không chạy đua WT/WS khi kết nối.
2. **WT được dùng khi đủ cả ba điều kiện:**
   * trình duyệt có `WebTransport` và **không phải iOS / WebKit**;
   * relay cho phép theo `transport.wt_mode`:
     * `off`: không dùng;
     * `opt_in` (mặc định khi ra mắt): chỉ khi người dùng bật "Mạng yếu: thử QUIC";
     * `auto` (sau này): client tự chọn WT khi phiên WS trước có dấu hiệu mạng xấu — tiêu chí chốt bằng số đo 4G;
   * thiết bị chưa bị ghi nhớ "WT hỏng" (WT chết giữa phiên → dùng WS cho thiết bị đó).
3. Relay luôn hỗ trợ cả hai khi `wt_mode ≠ off`; hai bên trong một phòng có thể khác transport. Wire format không đổi.
4. Khi dùng WT: uni stream dữ liệu sống suốt phiên, không FIN giữa phiên ([03-wire-protocol](../design/03-wire-protocol.md#ánh-xạ-lên-transport)).

## Hệ quả

* + Đường mặc định nhanh nhất ở mạng tốt, ổn định trên mọi trình duyệt, đơn giản hơn (không có race 2 kết nối).
* + Giữ được lợi thế của QUIC cho mạng mất gói nặng; bật dần bằng cấu hình, không cần đổi protocol.
* + Giai đoạn 1–2 chỉ cần WS; phần WT dồn về Giai đoạn 3.
* - Vẫn phải duy trì 2 transport ở relay và client.
* - `auto` chưa có tiêu chí; cần đo WS/WT bằng trình duyệt qua 4G thật (Giai đoạn 3) trước khi bật.
* - Xem lại khi WebKit sửa lỗi stream hoặc khi số đo 4G cho thấy WT hơn WS ≥ 30% (trung vị).
