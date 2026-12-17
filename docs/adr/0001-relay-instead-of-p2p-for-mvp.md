# ADR-0001: Dùng relay server thay vì P2P cho MVP

* **Trạng thái:** Accepted
* **Ngày:** 2026-12-17

## Bối cảnh

Cần truyền file giữa thiết bị khác mạng / khác NAT, chạy trên trình duyệt. WebRTC P2P cần STUN/TURN, tỉ lệ thất bại với NAT đối xứng / mạng di động cao, và vẫn phải có TURN (một dạng relay).

## Quyết định

Dùng **Rust relay server** chuyển tiếp dữ liệu đã mã hóa E2EE. P2P (WebRTC DataChannel) là hướng mở rộng sau MVP.

## Hệ quả

* + Hoạt động ổn định với mọi loại mạng; logic đơn giản, dễ kiểm soát quota.
* - Mọi byte đi qua server → tốn egress (giới hạn 10 TB/tháng trên Oracle Free); relay là điểm lỗi đơn.
