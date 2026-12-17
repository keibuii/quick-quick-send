# ADR-0006: Ngân sách egress ngày / tháng với chế độ tiết kiệm / tạm dừng

* **Trạng thái:** Accepted
* **Ngày:** 2026-12-17

## Bối cảnh

Relay chạy trên Oracle Cloud Free (1 OCPU / 6 GB, 10 TB egress/tháng cho cả tài khoản). Vượt 10 TB phát sinh phí; fan-out làm egress tăng theo số người nhận.

## Quyết định

`BudgetManager` đếm egress theo ngày (400 GiB) và tháng (8 TB), ghi đĩa mỗi phút. ≥ 80% → chế độ tiết kiệm (file 500 MiB, 3 người nhận); 100% → `BUDGET_EXHAUSTED` cho phòng mới, phòng đang truyền được chạy xong.

## Hệ quả

* + Không bao giờ phát sinh phí ngoài ý muốn; xuống cấp dần thay vì sập.
* - Kẻ lạm dụng nhiều IP có thể đẩy dịch vụ vào chế độ tạm dừng; giới hạn hiển thị cho người dùng thay đổi theo thời điểm.
