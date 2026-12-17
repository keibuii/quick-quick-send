# 02 — Mô hình Phòng

> Trạng thái: **Draft v0.1** · Liên quan: [03-wire-protocol](03-wire-protocol.md), [crypto-spec](../security/crypto-spec.md)

## Vai trò & định danh
* **Host (người gửi):** tạo phòng, duyệt / kick người nhận, gửi file. Mỗi phòng có đúng 1 host.
* **Receiver (người nhận):** vào phòng, chọn file muốn nhận. Tối đa `max_receivers` ([07-limits-and-quota](07-limits-and-quota.md)).
* **`peer_id`** (u32) do relay cấp: host = `1`, người nhận = `2, 3, ...` (không tái sử dụng trong cùng phòng). `0` = relay.
* Người nhận **không thấy nhau**; chỉ host thấy danh sách thiết bị.

## Luồng chính
```text
Host                         Relay                         Receiver X
 |-- POST /api/v1/rooms ------>|  (kiểm tra quota IP)          |
 |<- room_code, host_token ----|                               |
 |-- JOIN_ROOM(host_token) --->|                               |
 |                             |<---------- JOIN_ROOM(receiver)|
 |<- PEER_JOINED(X) -----------|---- ROOM_JOINED(peer_id=X) -->|
 |<========== PAKE_MSG / KEY_CONFIRM (định tuyến theo peer_id) ===========>|
 |-- PEER_APPROVE(X) --------->|-------------------------------->|
 |-- FILE_ANNOUNCE (rõ) ------>|  (kiểm tra giới hạn, ghi nhận)  |
 |<- FILE_ANNOUNCE_ACK(ok) ----|                               |
 |-- MANIFEST (mã hóa riêng X)->|------------------------------->|
 |                             |<-------- FILE_ACCEPT(file_id) --|
 |<- FILE_ACCEPT(X) -----------|                               |
 |-- KEY_WRAP(X, file_id) ---->|-------------------------------->|  relay subscribe X vào file_id
 |== DATA_CHUNK (peer_id=0) ==>|==== fan-out tới mọi subscriber ==>|
 |<- CHUNK_ACK(X) -------------|<--------------------------------|
 |-- FILE_DONE --------------->|-------------------------------->|
 |<- FILE_VERIFIED(X) ---------|<--------------------------------|
```

## Quy tắc
* **Bắt đầu truyền:** ngay khi có **người nhận đầu tiên** được cấp `KEY_WRAP` cho file đó. Người accept muộn hơn nhận phần còn lại qua luồng live và **bù phần đầu** bằng `RESUME_REQUEST` ([04-transfer-and-resume](04-transfer-and-resume.md)).
* **Vào muộn:** người nhận được vào phòng bất cứ lúc nào (kể cả khi đang truyền) cho tới khi đủ số lượng hoặc phòng bị khóa.
* **Rời phòng:** người nhận rời không ảnh hưởng ai khác. Host mất kết nối → room giữ trong thời gian ân hạn; hết hạn → đóng phòng, báo cho mọi người nhận.
* **Kick:** host gửi `KICK(peer_id)` → relay ngắt kết nối, hủy mọi subscription của peer đó; host không cấp `file_key` mới cho peer bị kick.
* **Host giữ file:** host cần giữ quyền truy cập file cho tới khi mọi subscriber đã `FILE_VERIFIED`, rời phòng hoặc hết thời gian chờ.

## Mã ghép đôi

```text
   4821 - 913507
   ^^^^   ^^^^^^
   |      PIN 6 số: mật khẩu PAKE, KHÔNG BAO GIỜ gửi lên server
   room_code 4 số: server dùng để tìm phòng
```

* QR: `https://<host>/r/<room_code>#k=<secret 128-bit base64url>` — `#fragment` không được gửi lên server.
* `room_code` sinh ngẫu nhiên, không trùng với phòng đang mở; thu hồi khi phòng đóng.

## Vòng đời phòng

```mermaid
stateDiagram-v2
    [*] --> Waiting: POST /api/v1/rooms + JOIN_ROOM(host_token)
    Waiting --> Active: có người nhận được KEY_WRAP
    Waiting --> Closed: idle_ttl hết hạn
    Active --> Active: người nhận vào / rời
    Active --> HostAway: host mất kết nối
    HostAway --> Active: host reconnect (session_token)
    HostAway --> Closed: disconnect_grace hết hạn
    Active --> Closed: host đóng phòng / max_room_lifetime / vượt quota
    Closed --> [*]: gửi ROOM_CLOSED, giải phóng room_code
```

* `LOCK_ROOM` là cờ độc lập với trạng thái: phòng bị khóa vẫn truyền bình thường nhưng từ chối `JOIN_ROOM` mới.

## Vòng đời người nhận

```mermaid
stateDiagram-v2
    [*] --> Joined: JOIN_ROOM
    Joined --> Paired: PAKE + KEY_CONFIRM ok
    Joined --> Removed: KEY_CONFIRM sai (đếm thất bại)
    Paired --> Approved: PEER_APPROVE(true)
    Paired --> Removed: PEER_APPROVE(false)
    Approved --> Approved: nhận MANIFEST / accept / reject file
    Approved --> Disconnected: mất kết nối
    Disconnected --> Approved: reconnect (session_token)
    Disconnected --> Removed: disconnect_grace hết hạn
    Approved --> Removed: KICK / rời phòng
    Removed --> [*]
```

Trạng thái theo từng file của một người nhận (do relay theo dõi): `Offered → Accepted → Subscribed (Live ⇄ Lagging) → Verified` hoặc `Rejected` / `Cancelled`.
