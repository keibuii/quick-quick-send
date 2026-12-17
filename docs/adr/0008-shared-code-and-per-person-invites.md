# ADR-0008: Vào phòng bằng mã chung (mặc định) và lời mời riêng dùng 1 lần (tùy chọn)

* **Trạng thái:** Accepted
* **Ngày:** 2026-12-17

## Bối cảnh

Host tạo mã rồi gửi cho người nhận, thường qua chat. Mã chung chỉ chứng minh người vào **biết mã**, không chứng minh **là ai**; tên thiết bị do người vào tự khai. Với nhiều người nhận, so SAS từng người phiền và dễ nhầm.

## Quyết định

* **Mã chung** (`room_code` + PIN / secret QR) giữ làm mặc định; duyệt bằng tay với SAS 4 emoji.
* **Lời mời riêng**: host bấm "Thêm người nhận", đặt tên; mỗi lời mời có `invite_id` (relay biết) + `invite_secret` 128-bit (chỉ trong `#fragment`), dùng làm password PAKE (`mode = 0x03`). Lời mời **dùng 1 lần**, đăng ký / thu hồi qua `INVITE_UPDATE`; host có thể bật tự duyệt cho lời mời và tắt mã chung (`shared_code = false`).
* Màn hình duyệt hiển thị tên lời mời (do host đặt) hoặc tên tự khai (⚠️ nếu trùng), SAS và gợi ý phụ.

## Hệ quả

* + Host biết chắc thiết bị nào nhận lời mời của ai; link bị lộ được phát hiện (người được mời không vào được).
* + Không lộ secret cho relay; không cần REST mới.
* - Thêm UI quản lý lời mời và trạng thái lời mời ở relay.
* - Tự duyệt + link bị lộ trước khi dùng → kẻ dùng trước nhận được file (TH-20); chỉ khuyến nghị tự duyệt khi trao link trực tiếp.
