# Threat Model

> Trạng thái: **Draft v0.1** · Liên quan: [crypto-spec](crypto-spec.md), [security-guidelines](security-guidelines.md)

## 1. Tài sản cần bảo vệ

| # | Tài sản | Mục tiêu |
| :--- | :--- | :--- |
| A1 | Nội dung file | Bí mật, toàn vẹn |
| A2 | Metadata file (tên, MIME, `last_modified`, hash) | Bí mật |
| A3 | PIN / secret QR, `pair_key`, `file_key` | Bí mật |
| A4 | Quyền nhận file (chỉ người được host duyệt) | Kiểm soát truy cập |
| A5 | Tài nguyên relay: RAM, CPU, băng thông, **ngân sách egress 10 TB/tháng** | Sẵn sàng, không phát sinh chi phí |
| A6 | Dữ liệu vận hành (IP, `device_name`, log) | Riêng tư, tối thiểu hóa |

## 2. Đối tượng tấn công

| Mã | Đối tượng | Khả năng |
| :--- | :--- | :--- |
| T1 | **Relay tò mò / bị chiếm quyền** (kể cả nhà vận hành) | Đọc, sửa, chèn, xóa, phát lại mọi frame; thay đổi khóa công khai PAKE |
| T2 | Kẻ nghe lén trên mạng | Quan sát / chặn lưu lượng (đã có TLS/QUIC) |
| T3 | **Người lạ dò phòng** | Biết hoặc đoán `room_code`, thử PIN, cố vào phòng trước người nhận thật |
| T4 | Người nhận độc hại (đã được duyệt) | Nhận file rồi phát tán; gửi bản tin sai; cố làm chậm phòng |
| T5 | Kẻ lạm dụng tài nguyên | Tạo nhiều phòng, upload lớn, dùng relay làm kho phát tán, DoS |
| T6 | Người gửi độc hại | Gửi file chứa mã độc, tên file đánh lừa |
| T7 | Kẻ tấn công chuỗi cung ứng / phân phối JS | Phục vụ JS sửa đổi cho trình duyệt |

## 3. Mối đe dọa & biện pháp

| ID | Mối đe dọa | Tác nhân | Biện pháp | Rủi ro còn lại |
| :--- | :--- | :--- | :--- | :--- |
| TH-01 | Relay đọc nội dung / tên file | T1 | E2EE AES-256-GCM; `MANIFEST` mã hóa bằng `pair_key` | Relay thấy kích thước, số người nhận, thời điểm |
| TH-02 | Relay làm MITM khi ghép đôi | T1 | PAKE (SPAKE2) dựa trên PIN / secret **không đi qua relay**; `KEY_CONFIRM`; SAS 4 emoji; host cam kết bản tin SPAKE2 trước khi thấy bản tin của thành viên, nên relay biết PIN (bị lộ) cũng không thử lại được cho SAS 2 lượt trùng nhau ([ADR-0012](../adr/0012-host-commits-before-the-member-speaks.md)) | Mỗi lượt ghép là 1 lần đoán PIN; host chỉ trả lời tối đa 10 lần chưa được xác nhận (xác suất 10⁻⁵ mỗi phòng, [crypto-spec §3](crypto-spec.md#3-pake-giữa-host-và-từng-thành-viên)). PIN lộ + relay xấu: SAS trùng ngẫu nhiên với xác suất 2⁻²⁴ mỗi lượt, và mỗi lượt là một lần ghép người thật nhìn thấy |
| TH-03 | Người lạ vào phòng và nhận file | T3 | PAKE + host **duyệt từng thiết bị** (so SAS) + **lời mời riêng dùng 1 lần, tên do host đặt** + giới hạn 3 lần PAKE thất bại → khóa phòng | Người dùng bấm duyệt nhầm thiết bị lạ |
| TH-04 | Dò `room_code` hàng loạt; chiếm ghế hoặc làm khóa phòng khi đã biết mã | T3 | Rate limit `JOIN_ROOM` theo mạng, và với IPv6 theo cả khối `/56`, `/48` (`ipv6_56_factor`, `ipv6_48_factor`); giới hạn chung `failed_lookup_rate` cho mã sai của mọi client (cả `JOIN_ROOM` lẫn API `seat`); `room_code` ngẫu nhiên, phòng hết hạn; thành viên chưa duyệt mất ghế khi rớt mạng hoặc sau `approval_timeout`; khóa phòng đếm theo mạng (IPv6: theo `/48`), host mở lại được | Botnet nhiều IP chỉ làm mọi người phải chờ vào phòng (`failed_lookup_rate`), không dò nhanh hơn được; mã chỉ 4 số nên ai có mã vẫn chiếm tạm được ghế chờ duyệt |
| TH-05 | Sửa / tráo / phát lại chunk | T1, T2 | AES-GCM tag + AAD (`file_id`, `chunk_index`, `total_chunks`); SHA-256 toàn file | — |
| TH-06 | Người bị kick tiếp tục nhận file mới | T4 | Relay xóa subscription; host không cấp `file_key` mới | Giữ được file / khóa đã nhận trước đó (không tránh được) |
| TH-07 | Người nhận phát tán file sau khi nhận | T4 | Ngoài phạm vi kỹ thuật | Chấp nhận |
| TH-08 | Cạn RAM relay (frame lớn, hàng đợi phình, mở hàng loạt kết nối) | T5 | Kiểm tra `length` trước khi đọc payload; mọi hàng đợi (dữ liệu, điều khiển, chờ điều tiết) có giới hạn theo byte hoặc số frame; `global_buffer`; `max_connections` cho cả relay và từng mạng; timeout 5 s mỗi bước bắt tay | Botnet nhiều IP vẫn chiếm được `capacity.max_connections` |
| TH-09 | Đốt ngân sách egress / phát sinh chi phí | T5 | `max_file_size`, quota IP (IPv6: theo cả `/56`, `/48`), `max_room_control_egress` cho bản tin điều khiển, `daily_egress` / `monthly_egress`, chế độ tiết kiệm / tạm dừng | Kẻ tấn công nhiều IP có thể đẩy server vào chế độ tạm dừng (DoS dịch vụ, không tốn tiền) |
| TH-10 | Dùng relay như kho / CDN phát tán nội dung | T5 | Relay không lưu file; phòng có `max_room_lifetime`; giới hạn người nhận | Không kiểm duyệt được nội dung (do E2EE) → cần điều khoản sử dụng |
| TH-11 | File chứa mã độc, tên đánh lừa (`invoice.pdf.exe`) | T6 | UI hiển thị **phần mở rộng thật**, cảnh báo loại file thực thi khi chọn nhận (theo phần mở rộng, `web/src/lib/executable.ts`); không tự mở file | Người dùng vẫn mở file |
| TH-12 | Chiếm phiên bằng `session_token` | T1, T3 | Token 256-bit ngẫu nhiên, chỉ hợp lệ trong phòng, hết hạn khi phòng đóng; reconnect vẫn cần khóa E2EE đã lưu | Relay (T1) có token nhưng không có khóa |
| TH-13 | JS độc hại được phục vụ cho trình duyệt | T7 | CSP nghiêm ngặt, không script bên thứ ba, khóa phụ thuộc, build tái lập, frontend tách khỏi relay | **Rủi ro cố hữu của E2EE trên web**: ai kiểm soát nơi phục vụ JS có thể phá E2EE |
| TH-14 | Lộ PIN qua log / analytics | T1, T2 | PIN không bao giờ rời client; secret QR nằm trong `#fragment`; không dùng analytics bên thứ ba | Người dùng tự chia sẻ mã qua kênh không an toàn |
| TH-15 | Rò rỉ dữ liệu cá nhân qua log relay | T1 | Không log IP thô, `device_name`, token, `room_code` (log ghi phòng bằng số thứ tự); `Debug` của các kiểu chứa token bỏ trường đó; giữ log 7 ngày | — |
| TH-16 | Chiếm vai trò host chỉ bằng `room_code` | T3 | `host_token` 256-bit trả về từ `POST /api/v1/rooms`, bắt buộc khi `JOIN_ROOM(role=host)` | — |
| TH-17 | Trang web khác gọi API / mở kết nối tới relay (lạm dụng quota) | T5 | Kiểm tra `Origin` với `server.allowed_origins` cho REST, WS, WT | Client không phải trình duyệt có thể giả `Origin` → vẫn bị quota IP chặn |
| TH-18 | Thành viên gửi ngược file độc hại / spam cho host | T4 | Host phải **Nhận / Từ chối** từng file; quota IP của thành viên; `max_concurrent_senders`; giới hạn phòng tính chung; TH-11 áp dụng cho host khi nhận | Host vẫn có thể mở file độc hại |
| TH-19 | *(Tương lai, `mesh`)* Host giới thiệu sai khóa danh tính trong `ROSTER` | T1 nếu host bị chiếm | `ROSTER` E2EE với từng thành viên (relay không sửa được); SAS tùy chọn giữa 2 thành viên | Thành viên phải tin host — chấp nhận vì host là chủ phòng |
| TH-20 | Link lời mời bị chuyển tiếp / lộ trước khi người được mời dùng | T3 | Lời mời dùng 1 lần; người được mời không vào được → host biết, thu hồi (`INVITE_UPDATE`); tự duyệt chỉ nên bật khi trao link trực tiếp | Nếu bật tự duyệt và link bị lộ, kẻ dùng trước nhận được file |
| TH-21 | Thành viên gửi bản tin vượt quyền (nhắm thành viên khác, giả làm chủ file) | T4 | Relay cưỡng chế `send_policy` + `owner_peer`; AAD của `KEY_WRAP` / `MANIFEST` gắn chiều O → T | — |

## 4. Giả định tin cậy

* Thiết bị của host và người nhận không bị chiếm quyền.
* Trình duyệt cài đặt đúng Web Crypto / TLS.
* Kênh truyền mã ghép đôi (nói trực tiếp, quét QR) không bị kẻ tấn công nghe được; nếu bị lộ, bước **duyệt thiết bị** là lớp bảo vệ cuối.
* Nguồn phục vụ JS (hosting frontend) được tin cậy (xem TH-13).

## 5. Ngoài phạm vi

* Ẩn danh trước relay (relay biết IP).
* Chống phân tích lưu lượng (kích thước, thời điểm).
* Bảo vệ file sau khi đã lưu xuống thiết bị người nhận.

## 6. Rà soát

Threat model được rà soát lại khi: thay đổi protocol, thêm tính năng P2P / tài khoản / nhiều relay, hoặc trước mỗi bản phát hành lớn.
