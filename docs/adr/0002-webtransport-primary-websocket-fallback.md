# ADR-0002: WebTransport làm transport chính, WebSocket làm fallback

* **Trạng thái:** Superseded by [ADR-0009](0009-websocket-default-webtransport-opt-in.md)
* **Ngày:** 2026-12-17

## Bối cảnh

QUIC giảm head-of-line blocking và chịu mất gói tốt trên mạng di động, nhưng hỗ trợ trình duyệt chưa đồng đều, UDP có thể bị chặn, và QUIC tốn CPU hơn TCP trên máy 1 core.

## Quyết định

Client thử **WT và WS song song** (WT ưu tiên ~300 ms), dùng kết nối thành công trước, ghi nhớ lựa chọn. Cả hai dùng chung framing 12 byte. Relay chuyển đổi WT ↔ WS.

## Hệ quả

* + Luôn kết nối được; tận dụng QUIC khi có thể.
* - Phải duy trì 2 transport; trên 1 OCPU, WT có thể chậm hơn WS → cần benchmark để chọn mặc định.
