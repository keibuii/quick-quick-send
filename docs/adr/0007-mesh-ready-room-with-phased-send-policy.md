# ADR-0007: Phòng sẵn sàng cho "ai gửi cho ai cũng được", bật dần bằng `send_policy`

* **Trạng thái:** Accepted
* **Ngày:** 2026-12-17

## Bối cảnh

Người dùng muốn thành viên gửi ngược file cho host, và về lâu dài mọi người trong phòng gửi được cho nhau. Làm đầy đủ ngay (khóa danh tính, roster, định tuyến mọi chiều, UI nhóm) tốn thêm 2–3 tuần; làm hẹp rồi mở rộng sau thì phải đổi wire protocol (tăng `version`, sửa cả codec Rust và TS).

## Quyết định

* Wire protocol được thiết kế cho phòng nhiều chiều ngay từ đầu: mỗi file có **chủ file** (`owner_peer`) và **`targets`** trong `FILE_ANNOUNCE`; bản tin phản hồi luôn định tuyến về chủ file; `KEY_WRAP` có byte `wrap_alg`; dành sẵn `IDENTITY_KEY` (0x12), `ROSTER` (0x13).
* Relay cưỡng chế `send_policy` của phòng trong một module thuần (`policy.rs`):
  * `host_only` — chỉ host gửi.
  * `host_and_members` — **mặc định MVP**: host ↔ thành viên (thành viên chỉ gửi được cho host).
  * `mesh` — **tương lai**: relay MVP trả `POLICY_NOT_SUPPORTED`.
* Trong `mesh`, host là người giới thiệu tin cậy: phát `ROSTER` (E2EE) chứa khóa danh tính ECDH P-256 của thành viên; khóa giữa 2 thành viên dẫn xuất từ ECDH ([crypto-spec §8](../security/crypto-spec.md#8-tương-lai-khóa-danh-tính-cho-mesh)).

## Hệ quả

* + MVP có gửi ngược cho host mà không thêm khái niệm mới ngoài chủ file / targets; bật `mesh` sau này không đổi header hay bản tin hiện có.
* + Engine gửi / nhận dùng chung cho mọi vai trò.
* - Relay phức tạp hơn một chút (bảng file, kiểm tra chính sách); thêm ~1 tuần vào MVP.
* - Có nhiều người gửi đồng thời → cần `max_concurrent_senders` để giữ tải CPU / egress trên máy 1 OCPU.
