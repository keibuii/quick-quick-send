# 02 — Mô hình Phòng

> Trạng thái: **Accepted v1.0** (sau Giai đoạn 0, 2026-12-17) · Liên quan: [03-wire-protocol](03-wire-protocol.md), [09-api-and-data-flow](09-api-and-data-flow.md), [crypto-spec](../security/crypto-spec.md), ADR [0007](../adr/0007-mesh-ready-room-with-phased-send-policy.md), [0008](../adr/0008-shared-code-and-per-person-invites.md)

## Vai trò & định danh

* **Host (chủ phòng):** tạo phòng, tạo mã / lời mời, duyệt / kick thành viên, khóa phòng, gửi file. Mỗi phòng có đúng 1 host.
* **Thành viên (member):** thiết bị đã vào phòng. Nhận file từ host; trong MVP còn **gửi được file cho host**. Tối đa `max_receivers` ([07-limits-and-quota](07-limits-and-quota.md)).
* **Chủ file:** người đã khai báo (`FILE_ANNOUNCE`) một file — host hoặc thành viên. Mỗi file có `owner_peer` và `targets` riêng.
* **`peer_id`** (u32) do relay cấp: host = `1`, thành viên = `2, 3, ...` (không tái sử dụng trong cùng phòng). `0` = relay.
* Trong MVP thành viên **không thấy nhau**; chỉ host thấy danh sách thiết bị.

## Chính sách gửi (`send_policy`)

Phòng được thiết kế để sau này **ai gửi cho ai cũng được**, nhưng bật dần theo chính sách do host chọn khi tạo phòng:

| Chính sách | Hành vi | Trạng thái |
| :--- | :--- | :--- |
| `host_only` | Chỉ host gửi; thành viên chỉ nhận | Hỗ trợ (tùy chọn) |
| `host_and_members` | Host gửi cho thành viên; **thành viên gửi ngược cho host** | **Mặc định MVP** |
| `mesh` | Mọi thành viên gửi cho bất kỳ ai trong phòng; thành viên thấy nhau qua `ROSTER` do host xác nhận | **Tương lai** — protocol đã dành sẵn |

* Relay cưỡng chế chính sách ở `FILE_ANNOUNCE` (`targets`), `MANIFEST`, `KEY_WRAP` ([03-wire-protocol](03-wire-protocol.md#chính-sách-gửi-send_policy--relay-cưỡng-chế)).
* Trong `host_and_members`, thành viên chỉ được đặt `targets = [1]`; host luôn thấy yêu cầu **Nhận / Từ chối** cho file gửi tới.

## Cách vào phòng: mã chung & lời mời riêng

Host tạo mã và gửi cho người nhận (nói trực tiếp, cho quét QR, hoặc gửi link qua chat). Có 2 kiểu, dùng cùng lúc được:

| | **Mã chung** (mặc định) | **Lời mời riêng** ("Thêm người nhận") |
| :--- | :--- | :--- |
| Tạo | Tự động khi tạo phòng | Host bấm "Thêm người nhận", gõ tên (vd "Lan") |
| Dạng | Mã `4821-913507` hoặc link `…/r/4821#k=<secret>` | Chỉ link / QR: `…/r/4821?i=<invite_id>#k=<secret riêng>` |
| Số lần dùng | Nhiều người, tới khi khóa phòng | **1 lần** — bị thu hồi ngay sau khi ghép đôi thành công |
| Tên hiển thị khi duyệt | Tên thiết bị **do người vào tự khai** + SAS | **Tên do host đặt** ("Lan") + SAS |
| Duyệt | Bắt buộc bằng tay | Bằng tay, hoặc **tự duyệt** nếu host bật |
| Khi bị chuyển tiếp / lộ | Người lạ vào được, chỉ bị chặn ở bước duyệt | Người lạ dùng trước → Lan không vào được → host biết link bị lộ, thu hồi |

* Host có thể **tắt mã chung** (`shared_code = false`) để phòng chỉ nhận người có lời mời.
* Lời mời được đăng ký với relay bằng `INVITE_UPDATE` (chỉ `invite_id`, không có secret); relay từ chối `JOIN_ROOM` có `invite_id` lạ / đã dùng / đã thu hồi, hoặc không có `invite_id` khi `shared_code = false` (`INVITE_INVALID`).
* Phía relay, một lời mời **bị giữ** bởi thành viên đã vào bằng nó (người khác không vào bằng nó được), **hết hiệu lực** khi host duyệt thành viên đó (`PEER_APPROVE(true)`), và **được trả lại** nếu thành viên đó bị từ chối hoặc rời phòng trước khi được duyệt. `INVITE_UPDATE(remove)` của host sau đó không còn bắt buộc nhưng vô hại.
* Host **thu hồi** (`INVITE_UPDATE(remove)`) lời mời khi từ chối người đã ghép đôi xong bằng nó: ghép đôi thành công nghĩa là người đó biết secret, tức link đã lọt ra ngoài. Host tạo link mới cho người thật.
* `INVITE_UPDATE` được áp dụng trọn vẹn hoặc không gì cả: `invite_id` sai dạng (base64url, 1–32 ký tự) → `ERROR PROTOCOL_VIOLATION`; vượt `max_invites` lời mời chưa dùng → `ERROR ROOM_QUOTA_EXCEEDED`.

### Mã chung

```text
   4821 - 913507
   ^^^^   ^^^^^^
   |      PIN 6 số: mật khẩu PAKE, KHÔNG BAO GIỜ gửi lên server
   room_code 4 số: server dùng để tìm phòng
```

* Link / QR: `https://<host>/r/<room_code>#k=<secret 128-bit base64url>` — `#fragment` không được gửi lên server.
* `room_code` sinh ngẫu nhiên, không trùng với phòng đang mở; thu hồi khi phòng đóng.

### Xác nhận đúng thiết bị khi duyệt

Màn hình host hiển thị mỗi thiết bị chờ duyệt với:
* **SAS — 4 emoji** (dẫn xuất từ `K_pake` qua `sas_seed`, [crypto-spec §3](../security/crypto-spec.md#3-pake-giữa-host-và-từng-thành-viên)); cùng 4 emoji hiện to trên màn hình thiết bị kia. Khớp = host đang nói chuyện trực tiếp với đúng màn hình đó.
* Tên: tên lời mời (do host đặt) nếu vào bằng lời mời; ngược lại tên thiết bị tự khai (đánh dấu ⚠️ nếu trùng tên).
* Gợi ý phụ (chỉ tham khảo, do relay / client báo): thời điểm vào, loại thiết bị / trình duyệt, "cùng mạng với bạn" (IP công khai trùng host).

## Luồng chính — host gửi cho thành viên

```mermaid
sequenceDiagram
    participant H as Host
    participant R as Relay
    participant X as Thành viên X
    H->>R: POST /api/v1/rooms (send_policy)
    Note right of R: kiểm tra quota IP
    R-->>H: room_code, host_token
    H->>R: JOIN_ROOM(role = host, host_token)
    X->>R: JOIN_ROOM(role = member, invite_id?)
    R-->>X: ROOM_JOINED(peer_id = X)
    R->>H: PEER_JOINED(X, invite_id?)
    X->>R: PAKE_MSG(mode)
    R->>H: PAKE_MSG(mode) (định tuyến theo peer_id)
    H->>R: PAKE_MSG(commit)
    R->>X: PAKE_MSG(commit)
    X->>R: PAKE_MSG(spake2 của X)
    R->>H: PAKE_MSG(spake2 của X)
    H->>R: PAKE_MSG(spake2 của host), KEY_CONFIRM
    R->>X: PAKE_MSG(spake2 của host), KEY_CONFIRM
    X->>R: KEY_CONFIRM
    R->>H: KEY_CONFIRM
    Note over H: so SAS, xem tên → Duyệt
    H->>R: PEER_APPROVE(X)
    R->>X: PEER_APPROVE
    H->>R: FILE_ANNOUNCE (targets = [X, ...])
    Note right of R: kiểm tra giới hạn + send_policy, ghi owner_peer = 1
    R-->>H: FILE_ANNOUNCE_ACK(ok)
    H->>R: MANIFEST (mã hóa riêng cho X)
    R->>X: MANIFEST
    X->>R: FILE_ACCEPT(file_id)
    R->>H: FILE_ACCEPT(X)
    H->>R: KEY_WRAP(X, file_id)
    R->>X: KEY_WRAP
    Note right of R: subscribe X vào file_id
    H->>R: DATA_CHUNK (peer_id = 0)
    R->>X: fan-out tới mọi subscriber
    X->>R: CHUNK_ACK
    R->>H: CHUNK_ACK(X)
    H->>R: FILE_DONE
    R->>X: FILE_DONE
    X->>R: FILE_VERIFIED
    R->>H: FILE_VERIFIED(X)
```

## Luồng phụ — thành viên gửi ngược cho host (`host_and_members`)

```mermaid
sequenceDiagram
    participant L as Thành viên Lan (peer 2)
    participant R as Relay
    participant H as Host
    Note over L,H: Đã ghép đôi và được duyệt, dùng lại pair_key
    L->>R: FILE_ANNOUNCE(f9, targets = [1])
    Note right of R: send_policy cho phép, kiểm tra giới hạn phòng + quota IP của Lan
    R-->>L: FILE_ANNOUNCE_ACK(ok)
    L->>R: MANIFEST (mã hóa bằng pair_key)
    R->>H: MANIFEST (từ peer 2)
    Note over H: "Lan muốn gửi cho bạn: video.mp4 (300 MB)" → Nhận / Từ chối
    H->>R: FILE_ACCEPT(f9)
    R->>L: FILE_ACCEPT
    L->>R: KEY_WRAP(f9)
    R->>H: KEY_WRAP
    Note right of R: subscribe host vào f9
    L->>R: DATA_CHUNK
    R->>H: DATA_CHUNK
    L->>R: FILE_DONE
    R->>H: FILE_DONE
    H->>R: FILE_VERIFIED(f9, ok)
    R->>L: FILE_VERIFIED
```

## Quy tắc

* **Bắt đầu truyền:** ngay khi có **đích đầu tiên** được cấp `KEY_WRAP` cho file đó. Đích accept muộn hơn nhận phần còn lại qua luồng live và **bù phần đầu** bằng `RESUME_REQUEST` ([04-transfer-and-resume](04-transfer-and-resume.md)).
* **Vào muộn:** thành viên được vào phòng bất cứ lúc nào (kể cả khi đang truyền) cho tới khi đủ số lượng hoặc phòng bị khóa.
* **Rời phòng:** thành viên rời không ảnh hưởng ai khác; các file **do thành viên đó làm chủ** bị hủy (`CANCEL`) sau `disconnect_grace`. Host mất kết nối → phòng giữ trong thời gian ân hạn; hết hạn → đóng phòng, báo cho mọi thành viên.
* **Kick:** host gửi `KICK(peer_id)` → relay ngắt kết nối, hủy mọi subscription và mọi file do peer đó làm chủ; không ai cấp `file_key` mới cho peer bị kick.
* **Chủ file giữ file:** chủ file cần giữ quyền truy cập file cho tới khi mọi subscriber đã `FILE_VERIFIED`, rời phòng hoặc hết thời gian chờ.
* **Đồng thời:** tối đa `max_concurrent_senders` chủ file đang truyền trong một phòng (mặc định 2); vượt → `FILE_ANNOUNCE_ACK(ok = false, SERVER_BUSY)`. Một file được tính là "đang truyền" từ `FILE_ANNOUNCE` tới khi chủ file gửi `FILE_DONE` hoặc `CANCEL` nó; phần gửi lại sau `FILE_DONE` (theo `RESUME_REQUEST`) không chiếm chỗ.
* **Giới hạn file tính trên cả đời phòng:** `max_files_per_room` và `max_room_upload` cộng dồn mọi `FILE_ANNOUNCE` được chấp nhận; file bị hủy hoặc chủ file rời phòng không trả lại hạn mức.
* **Hủy file:** `CANCEL` của chủ file gửi tới **mọi đích** của file và dừng fan-out; `CANCEL` của một đích chỉ hủy đăng ký đích đó và được chuyển cho chủ file. `CANCEL` không có `file_id` áp dụng cho mọi file mà người gửi làm chủ hoặc là đích; relay chuyển tiếp thành từng `CANCEL` có `file_id`.

## Vòng đời phòng

```mermaid
stateDiagram-v2
    [*] --> Waiting: POST /api/v1/rooms + JOIN_ROOM(host_token)
    Waiting --> Active: có đích đầu tiên được KEY_WRAP
    Waiting --> Closed: idle_ttl hết hạn
    Active --> Active: thành viên vào / rời
    Active --> HostAway: host mất kết nối
    HostAway --> Active: host reconnect (session_token)
    HostAway --> Closed: disconnect_grace hết hạn
    Waiting --> Closed: host đóng phòng (CLOSE_ROOM)
    Active --> Closed: host đóng phòng (CLOSE_ROOM) / max_room_lifetime / vượt quota
    Closed --> [*]: gửi ROOM_CLOSED, giải phóng room_code
```

* `LOCK_ROOM` là cờ độc lập với trạng thái: phòng bị khóa vẫn truyền bình thường nhưng từ chối `JOIN_ROOM` mới (`ROOM_LOCKED`); kết nối lại bằng `session_token` vẫn được nhận.
* Relay đếm số **mạng** (IPv4, IPv6 `/64`) có thành viên **chưa được duyệt** bị host từ chối (`PEER_APPROVE(false)`) hoặc kick — dấu hiệu nhập sai PIN. Đủ `max_pake_failures` mạng thì relay tự khóa phòng, kể cả khi app host chưa gửi `LOCK_ROOM` ([crypto-spec](../security/crypto-spec.md#3-pake-giữa-host-và-từng-thành-viên)). Đếm theo mạng chứ không theo lượt: người lạ biết mã phòng 4 số không tự mình khóa được phòng bằng cách vào rồi để bị từ chối nhiều lần. Host gửi `LOCK_ROOM(locked = false)` thì phòng mở lại và bộ đếm về 0.
* Hết `max_room_lifetime` hoặc `idle_ttl` (host chưa duyệt thành viên nào) → `ROOM_CLOSED(expired)`; host hết `disconnect_grace` → `ROOM_CLOSED(host_left)`. Relay gửi `ROOM_CLOSED` cho mọi peer đang kết nối rồi đóng kết nối.

* Host rời hẳn thì gửi `CLOSE_ROOM` → `ROOM_CLOSED(closed_by_host)` ngay, phòng được trả lại cho `max_open_rooms`. Chỉ mất kết nối (kể cả tắt tab, hết pin) thì relay **không** biết host có quay lại hay không, nên vẫn giữ phòng hết `disconnect_grace`; `PING` phát hiện được mất kết nối chứ không cho biết ý định.

* **Host quay lại phòng:** bản tin gửi vào kết nối đã chết thì mất, nên mỗi lần host vào phòng relay báo lại toàn bộ: `ROOM_JOINED.members`, rồi với từng thành viên là `PEER_JOINED(reconnect = true)` nếu đang kết nối hoặc `PEER_LEFT` nếu đang vắng. Thành viên đang kết nối cũng nhận `PEER_JOINED` về host; ai chưa được duyệt thì ghép đôi lại từ đầu ([crypto-spec §3](../security/crypto-spec.md#3-pake-giữa-host-và-từng-thành-viên)).
* **Host vắng mặt:** mọi thành viên (kể cả người vào sau đó) nhận `PEER_LEFT` về host kèm thời gian còn lại, để giao diện báo "host đang mất kết nối".

## Vòng đời thành viên

```mermaid
stateDiagram-v2
    [*] --> Joined: JOIN_ROOM
    Joined --> Paired: PAKE + KEY_CONFIRM ok
    Joined --> Removed: KEY_CONFIRM sai (đếm thất bại)
    Paired --> Approved: PEER_APPROVE(true) hoặc tự duyệt (lời mời)
    Paired --> Removed: PEER_APPROVE(false)
    Approved --> Approved: nhận / gửi file
    Approved --> Disconnected: mất kết nối
    Disconnected --> Approved: reconnect (session_token)
    Disconnected --> Removed: disconnect_grace hết hạn
    Approved --> Removed: KICK / rời phòng
    Removed --> [*]
```

* Lời mời riêng chuyển sang trạng thái **đã dùng** khi thành viên vào bằng nó đạt `Paired`; host gửi `INVITE_UPDATE(remove)`.
* Relay không đọc được `KEY_CONFIRM` nên không phân biệt `Joined` với `Paired`; với relay chỉ có **chờ duyệt** và **đã duyệt**. Thành viên chờ duyệt chỉ được trao đổi `PAKE_MSG` / `KEY_CONFIRM` với host (và `PING`); mọi bản tin khác từ họ hoặc tới họ (trừ `PEER_APPROVE`, `KICK`) bị từ chối bằng `ERROR POLICY_VIOLATION`, nên không ai cấp được `KEY_WRAP` cho thiết bị chưa duyệt.
* **Chờ duyệt:** thành viên chưa được duyệt không giữ chỗ khi mất kết nối (bị xóa ngay, host nhận `PEER_LEFT(disconnected, grace_seconds = 0)`, phải ghép đôi lại từ đầu), và bị xóa như vậy nếu host chưa duyệt trong `approval_timeout` (2 phút). Hết hạn duyệt không tính là ghép đôi thất bại. Nhờ vậy người lạ không giữ được ghế trong phòng.
* **Mất kết nối** (thành viên đã duyệt, hoặc host): relay giữ chỗ `disconnect_grace` và báo host `PEER_LEFT(disconnected, grace_seconds)`. Trong thời gian đó `JOIN_ROOM` kèm `session_token` (host thì kèm thêm `host_token`) gắn kết nối mới vào **cùng `peer_id`**, giữ nguyên trạng thái duyệt và subscription; host nhận `PEER_JOINED(reconnect = true)`. Kết nối cũ (nếu còn) bị đóng, frame từ nó bị bỏ qua. Hết hạn → thành viên bị xóa, host nhận `PEER_LEFT(disconnected, grace_seconds = 0)`, các file do thành viên đó làm chủ bị `CANCEL(reason = "owner_left")` gửi tới subscriber.
* **Kick:** relay chuyển `KICK` tới chính thành viên đó (header `peer_id = 1`) để app hiển thị lý do, rồi đóng kết nối; host nhận `PEER_LEFT(kicked)`. Từ chối (`PEER_APPROVE(false)`) cũng xóa thành viên như vậy nhưng không gửi `PEER_LEFT`.

Trạng thái theo từng (file, đích) do relay theo dõi: `Offered → Accepted → Subscribed (Live ⇄ Lagging) → Verified` hoặc `Rejected` / `Cancelled`.
