# ADR-0012: Host cam kết bản tin SPAKE2 trước khi thành viên gửi bản tin của mình

* **Trạng thái:** Accepted
* **Ngày:** 2026-12-22

## Bối cảnh

Sau SPAKE2, host và thành viên so 4 emoji SAS (24 bit) để chắc không có ai đứng giữa ([crypto-spec §3](../security/crypto-spec.md#3-pake-giữa-host-và-từng-thành-viên)). Trước đây thành viên gửi `mode ‖ spake2_member` trước, host trả lời `spake2_host` sau.

Nếu PIN lộ (ví dụ người đứng cạnh nhìn thấy) và relay là kẻ xấu, relay làm 2 lượt ghép:

* Lượt B: relay đóng vai thành viên với host thật. Lượt này xong thì relay biết SAS của B.
* Lượt A: relay đóng vai host với thành viên thật. Vì host trả lời sau, relay đã thấy `spake2_member` rồi mới chọn `spake2_host`. Nó thử lại khoảng 2²⁴ lần SPAKE2 (vài phút trên một máy) cho tới khi SAS của A trùng SAS của B.

Hai người so emoji thấy giống nhau và duyệt. Relay đọc được mọi file.

Các lựa chọn đã cân nhắc:

1. Tăng số emoji (6 emoji = 36 bit). Việc thử lại vẫn làm được, chỉ chậm hơn, và người dùng phải so nhiều hơn.
2. Thành viên cam kết trước. Cách này cũng đúng, nhưng thành viên phải gửi `KEY_CONFIRM` sau khi mở cam kết, nên luồng dài hơn ở phía máy yếu hơn.
3. Host cam kết trước khi thấy bản tin của thành viên. Đây là cách ZRTP và các giao thức SAS khác vẫn dùng.

## Quyết định

Chọn cách 3. `PAKE_MSG` có 4 bước:

1. Thành viên gửi `mode` (1 B).
2. Host gửi `commit = SHA-256("qqs/v1/pake-commit" ‖ context ‖ spake2_host)` (32 B).
3. Thành viên gửi `spake2_member` (33 B).
4. Host gửi `spake2_host` (33 B) cùng `KEY_CONFIRM`; thành viên trả `KEY_CONFIRM`.

Thành viên kiểm tra cam kết trước khi làm gì khác. `transcript` gồm cả 4 payload theo thứ tự gửi.

Đây là thay đổi không tương thích ngược, nên `version` trong header tăng lên `0x02`.

## Hệ quả

* + Không bên nào biết SAS trước khi bản tin của mình đã cố định. Kẻ đứng giữa còn lại xác suất 2⁻²⁴ cho mỗi lượt thử, và mỗi lượt thử là một lần ghép đôi mà người thật nhìn thấy.
* + Relay không cần đổi gì: nó vẫn chỉ chuyển `PAKE_MSG` ≤ 64 B, và thành viên gửi 3 frame ghép đôi mỗi lượt, còn xa `max_pairing_frames`.
* − Thêm một vòng đi về qua relay trước khi hiện SAS (thường vài chục ms).
* − Client và relay phiên bản `0x01` không nói chuyện được với `0x02`. Hiện chưa có bản triển khai nào, nên không cần giai đoạn chuyển tiếp.
