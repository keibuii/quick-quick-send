# Architecture Decision Records (ADR)

Mỗi quyết định kiến trúc quan trọng được ghi thành một file `NNNN-<slug>.md` theo [template](template.md). ADR đã *Accepted* không sửa nội dung; muốn đổi thì viết ADR mới và đánh dấu ADR cũ là *Superseded by ADR-XXXX*.

| # | Quyết định | Trạng thái |
| :--- | :--- | :--- |
| [0001](0001-relay-instead-of-p2p-for-mvp.md) | Dùng relay server thay vì P2P cho MVP | Accepted |
| [0002](0002-webtransport-primary-websocket-fallback.md) | WebTransport làm transport chính, WebSocket làm fallback | Superseded by 0009 |
| [0003](0003-pake-pairing.md) | Ghép đôi bằng PAKE (SPAKE2) với PIN / secret không đi qua relay | Accepted |
| [0004](0004-multi-receiver-fanout-with-file-key.md) | Phòng nhiều người nhận: fan-out tại relay với `file_key` bọc theo người nhận | Accepted |
| [0005](0005-room-actor-model.md) | Relay dùng mô hình actor theo phòng | Accepted |
| [0006](0006-egress-budget-and-degraded-modes.md) | Ngân sách egress ngày / tháng với chế độ tiết kiệm / tạm dừng | Accepted |
| [0007](0007-mesh-ready-room-with-phased-send-policy.md) | Phòng sẵn sàng cho "ai gửi cho ai cũng được", bật dần bằng `send_policy` | Accepted |
| [0008](0008-shared-code-and-per-person-invites.md) | Vào phòng bằng mã chung (mặc định) và lời mời riêng dùng 1 lần (tùy chọn) | Accepted |
| [0009](0009-websocket-default-webtransport-opt-in.md) | WebSocket mặc định, WebTransport bật có điều kiện (`transport.wt_mode`) | Accepted |
| [0010](0010-room-actor-never-waits-while-handling-a-command.md) | Room actor không chờ trong lúc xử lý một lệnh: dữ liệu chờ, actor thì không | Accepted |
| [0011](0011-defer-webtransport.md) | Hoãn WebTransport: `wt_mode = "off"` mặc định tới khi listener WT được gia cố | Accepted |
| [0012](0012-host-commits-before-the-member-speaks.md) | Host cam kết bản tin SPAKE2 trước khi thành viên gửi bản tin của mình (SAS không thử lại được) | Accepted |
