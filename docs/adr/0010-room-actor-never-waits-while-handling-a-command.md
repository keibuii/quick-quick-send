# ADR-0010: Room actor không chờ trong lúc xử lý một lệnh

* **Trạng thái:** Accepted
* **Ngày:** 2026-12-21
* **Bổ sung cho:** [ADR-0005](0005-room-actor-model.md)

## Bối cảnh

ADR-0005 cấm actor `await` I/O mạng, nhưng actor vẫn chờ ở hai chỗ khi xử lý một `DATA_CHUNK`:

1. **Điều tiết egress:** actor `sleep` cho tới khi phần băng thông của phòng đủ cho chunk.
2. **Người nhận chậm:** actor chờ hàng đợi ra của người nhận vơi bớt, tối đa `lag_timeout` (người khác vẫn theo kịp) hoặc `stall_timeout` (mọi người nhận đều chậm).

Trong lúc chờ, actor không đọc lệnh nào, nên mọi frame điều khiển của phòng (duyệt, kick, `CHUNK_ACK`, `RESUME_REQUEST`, `PING`) xếp hàng sau các chunk. Đo với 20 phòng × 5 người nhận bị điều tiết ở 400 Mbit/s: `PING` → `PONG` qua actor mất **p50 13,6 s, p99 14,7 s** (không điều tiết: p50 12 ms) — kênh vào phòng là FIFO, frame điều khiển chờ sau tối đa `per_room_inbound` (8 chunk), mỗi chunk ~2 s. Kick một người nhận đang bị chờ cũng chỉ có tác dụng khi việc chờ kết thúc (tới 30 s).

## Quyết định

Actor không bao giờ chờ trong lúc xử lý một lệnh. Thứ phải chờ là **dữ liệu**, không phải actor:

1. **Điều tiết:** khi nhận chunk, actor kiểm tra, tính upload và xin phần băng thông ngay. Chưa tới lượt thì chunk vào hàng chờ của actor kèm thời điểm được gửi, giữ nguyên chỗ trong `per_room_inbound` (nên vẫn giữ chân chủ file và vẫn được tính vào `global_buffer`). Thời điểm đầu hàng là một timer trong vòng `select` của actor; tới hạn thì actor tra lại route (file có thể đã dừng, người nhận đã rời) rồi fan-out.
2. **Người nhận chậm:** chunk đầu hàng chờ người nhận đầy bằng sự kiện ("hàng đợi đã vơi" hoặc hạn chót), cũng trong vòng `select`, với cùng chính sách lagging / hold debt / stall như cũ.
3. **Thứ tự:** frame điều khiển được xử lý ngay nên có thể vượt chunk đang chờ — relay vốn nhận chunk đến sau `FILE_DONE`, và `CANCEL` / kick vượt lên là điều mong muốn (chunk của file đã dừng bị bỏ khi tới lượt). Riêng `FILE_DONE` được giữ sau các chunk đang chờ của chính chủ file, vì người nhận hỏi bù ngay sau khi thấy nó (`quietAfterDoneMs` 500 ms) và sẽ làm gửi lại các chunk chỉ đang bị giữ.

Mục 1 và 3 làm trước; mục 2 làm sau trên cùng nền.

## Hệ quả

* + Frame điều khiển luôn được xử lý trong vài mili giây, kể cả lúc server đông (đo lại: p50 1 ms, p99 12 ms ở cùng tải trên).
* + Kick / đóng phòng có tác dụng ngay, kể cả với người nhận đang kẹt (sau mục 2).
* + Heartbeat `busy_since` phản ánh lỗi treo thật, không còn tính thời gian chờ có chủ đích (sau mục 2 có thể hạ `stuck_after`).
* - Actor có thêm trạng thái (hàng chờ, chunk đang đợi người nhận) và nhiều ca thứ tự phải test hơn.
* - Phòng giữ chỗ truyền (`max_active_transfer_rooms`) tới khi hàng chờ rỗng, không phải tới `FILE_DONE`.
