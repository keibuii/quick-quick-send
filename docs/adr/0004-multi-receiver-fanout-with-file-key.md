# ADR-0004: Phòng nhiều người nhận: fan-out tại relay với `file_key` bọc theo người nhận

* **Trạng thái:** Accepted
* **Ngày:** 2026-12-17

## Bối cảnh

MVP cần 1 người gửi → nhiều người nhận, mỗi người accept / reject từng file. Mã hóa riêng cho từng người sẽ buộc host upload N lần.

## Quyết định

Mỗi file có `file_key` ngẫu nhiên, chunk mã hóa **một lần**; `file_key` được bọc bằng `pair_key` riêng (`KEY_WRAP`). Relay subscribe người nhận sau khi chuyển `KEY_WRAP`, fan-out bằng `Bytes` không copy. Người chậm bị đánh dấu tụt lại và bù bằng `RESUME_REQUEST`. Header thêm `peer_id` (12 byte).

## Hệ quả

* + Upload host không tăng theo N; người chậm không kéo cả phòng; một cơ chế bù cho vào muộn / tụt lại / rớt mạng.
* - Egress relay ∝ N; người bị kick giữ được khóa của file đã nhận; protocol phức tạp hơn.
