# 03 — Wire Protocol

> Trạng thái: **Accepted v1.0** (sau Giai đoạn 0, 2026-12-17) · Protocol version: `0x02` (`0x01` trước [ADR-0012](../adr/0012-host-commits-before-the-member-speaks.md)) · Nguồn chân lý cho cả `crates/qqs-protocol` và `web/src/core/protocol`.
>
> REST API, endpoint kết nối, schema đầy đủ và hướng dẫn gửi dữ liệu từng bước: [09-api-and-data-flow](09-api-and-data-flow.md). Vai trò & chính sách gửi trong phòng: [02-room-model](02-room-model.md).

Một lớp framing nhị phân dùng chung cho **WebTransport** (luồng byte) và **WebSocket** (mỗi frame = 1 binary message).

Protocol được thiết kế cho **phòng nhiều chiều** (mọi thành viên đều có thể là *chủ file* và gửi cho bất kỳ ai). Relay áp **chính sách gửi** của phòng (`send_policy`) để quyết định chiều nào được phép; MVP chỉ bật `host_and_members` (host ↔ thành viên). Mở rộng sang `mesh` sau này **không đổi wire format**.

## Header frame (12 byte, big-endian)
| Trường | Kích thước | Mô tả |
| :--- | :--- | :--- |
| `version` | 1 B | `0x02` |
| `msg_type` | 1 B | loại bản tin (bảng dưới) |
| `flags` | 1 B | bit0 = `ENCRYPTED`; các bit khác dự phòng |
| `reserved` | 1 B | `0x00` |
| `length` | 4 B (u32) | độ dài `payload` tính bằng byte |
| `peer_id` | 4 B (u32) | định tuyến (xem *Quy tắc định tuyến*) |
| `payload` | `length` B | nội dung |

* Trường `length` **bắt buộc** để tách frame trên stream của WebTransport.
* Relay từ chối frame có `length` vượt giới hạn (`chunk_size + 64` B cho `DATA_CHUNK`, `control_frame_max` = 64 KiB cho mọi loại khác, kể cả `msg_type` không biết) và đóng kết nối. Giới hạn được kiểm tra **ngay khi đọc xong 12 byte header**, trước khi nhận payload.
* `reserved` khác `0x00` hoặc bit `flags` chưa định nghĩa → lỗi framing.
* Cờ `ENCRYPTED` phải khớp loại bản tin: **= 1** cho `IDENTITY_KEY`, `ROSTER`, `MANIFEST`, `KEY_WRAP`, `DATA_CHUNK`, `FILE_DONE`; **= 0** cho mọi bản tin khác (JSON, `PAKE_MSG`, `KEY_CONFIRM`). `msg_type` không biết chấp nhận cờ bất kỳ.

## Định danh trong phòng

| Khái niệm | Ý nghĩa |
| :--- | :--- |
| `peer_id` | Do relay cấp: host = `1`, thành viên = `2, 3, ...` (không tái sử dụng trong phòng). `0` = relay / broadcast |
| **Host** | Chủ phòng: duyệt, kick, khóa phòng, quản lý lời mời |
| **Thành viên** (`role = "member"`) | Thiết bị đã vào phòng; trong MVP chủ yếu là người nhận |
| **Chủ file** (`owner_peer`) | Peer đã `FILE_ANNOUNCE` file đó — host, hoặc thành viên khi gửi cho host |
| **Đích của file** (`targets`) | Danh sách `peer_id` được mời nhận file, khai báo trong `FILE_ANNOUNCE` |
| **Subscriber** | Đích đã accept và đã được chủ file cấp `KEY_WRAP` → relay fan-out dữ liệu tới |

## Quy tắc định tuyến `peer_id`

| Chiều | Ý nghĩa `peer_id` |
| :--- | :--- |
| Client → relay | **Đích đến.** `0` = relay (bản tin relay xử lý) hoặc **broadcast tới mọi subscriber** của `file_id` (`DATA_CHUNK`, `FILE_DONE` do chủ file gửi); `X` = chỉ gửi cho peer X |
| Relay → client | **Nguồn.** `0` = relay, `X` = peer đã gửi |

* Mọi bản tin gắn với một file có **`file_id` 16 B dạng rõ ở đầu payload** (bản tin nhị phân) hoặc trường `file_id` (JSON) để relay định tuyến / kiểm tra mà không cần giải mã.
* Bản tin phản hồi về file (`FILE_ACCEPT`, `FILE_REJECT`, `CHUNK_ACK`, `RESUME_REQUEST`, `FILE_VERIFIED`) luôn được relay chuyển tới **chủ file**, bất kể `peer_id` client ghi.

### Chính sách gửi (`send_policy`) — relay cưỡng chế

| Chính sách | Ai được làm chủ file | `targets` hợp lệ | Thành viên thấy nhau? | Trạng thái |
| :--- | :--- | :--- | :--- | :--- |
| `host_only` | Chỉ host | thành viên đã duyệt | Không | Hỗ trợ |
| `host_and_members` | Host; thành viên | host → thành viên; thành viên → **chỉ host** (`targets = [1]`) | Không | **Mặc định MVP** |
| `mesh` | Mọi thành viên đã duyệt | bất kỳ peer đã duyệt (≠ chính mình) | Có (qua `ROSTER`) | **Tương lai** — relay MVP từ chối với `POLICY_NOT_SUPPORTED` |

Bản tin vi phạm chính sách → `ERROR POLICY_VIOLATION` (riêng `FILE_ANNOUNCE`: `FILE_ANNOUNCE_ACK(ok = false, POLICY_VIOLATION)`). Ngoài `mesh`, thành viên không gửi được bản tin nào có `peer_id` là thành viên khác (một bên luôn là host); `IDENTITY_KEY` / `ROSTER` → `ERROR POLICY_NOT_SUPPORTED`.

## Danh sách `msg_type`

Cột *Chiều* dùng: **H** = host, **M** = thành viên, **O** = chủ file, **T** = đích / subscriber của file, **R** = relay.

**Phiên & phòng** (payload JSON dạng rõ)
| Mã | Tên | Chiều | Payload | Mô tả |
| :--- | :--- | :--- | :--- | :--- |
| `0x01` | `HELLO` | client ↔ R | `protocol_version`, `capabilities` | Bản tin đầu tiên, thỏa thuận phiên bản |
| `0x02` | `JOIN_ROOM` | client → R | `room_code`, `role`, `device_name`, `host_token?`, `invite_id?`, `session_token?` | Vào phòng; `host_token` bắt buộc khi `role = host`; `invite_id` khi vào bằng lời mời riêng; `session_token` = reconnect. Relay làm sạch `device_name` trước khi báo cho người khác: bỏ ký tự điều khiển, ký tự vô hình và ký tự đổi chiều chữ, gộp khoảng trắng, tối đa 24 ký tự; client nhận `PEER_JOINED` làm sạch lại theo cùng quy tắc |
| `0x03` | `ROOM_JOINED` | R → client | `peer_id`, `session_token`, `limits`, `send_policy`, `members?`, `idle_seconds_left?` | Xác nhận, cấp token reconnect, báo giới hạn & chính sách. `members` chỉ gửi cho host: `peer_id` các thành viên còn giữ chỗ; ai không có trong danh sách là đã rời. `idle_seconds_left` chỉ gửi cho host khi **chưa có ai vào phòng**: số giây còn lại trước khi phòng tự đóng (`idle_ttl`). Luôn là bản tin **đầu tiên** sau `JOIN_ROOM` (kể cả khi reconnect lúc phòng đang truyền) |
| `0x04` | `PEER_JOINED` | R → H, M | `peer_id`, `device_name`, `invite_id?`, `reconnect` | Có thành viên vào / kết nối lại. Gửi cho thành viên thì luôn nói về **host** vừa quay lại (`peer_id = 1`, `device_name` rỗng) |
| `0x05` | `PEER_LEFT` | R → H, M | `peer_id`, `reason`, `grace_seconds` | Thành viên rời / mất kết nối; `grace_seconds = 0` = đã bị xóa khỏi phòng. Gửi cho thành viên thì luôn nói về **host** đang vắng mặt, kèm số giây trước khi phòng đóng |
| `0x06` | `PEER_APPROVE` | H → R → M | `approved` | Host duyệt / từ chối thành viên (header `peer_id` = thành viên); thành viên chỉ nhận `PEER_APPROVE` và `KICK` có nguồn là host |
| `0x07` | `KICK` | H → R (→ M bị kick) | `peer_id`, `reason` | Đuổi thành viên; relay chuyển tiếp cho người bị kick rồi đóng kết nối |
| `0x08` | `LOCK_ROOM` | H → R | `locked` | Khóa / mở nhận người mới |
| `0x09` | `ROOM_CLOSED` | R → H, M | `reason` | Phòng đóng; relay đóng kết nối ngay sau đó |
| `0x0A` | `INVITE_UPDATE` | H → R | `add[]`, `remove[]`, `shared_code` | Đăng ký / thu hồi `invite_id`; bật / tắt vào bằng mã chung |
| `0x0B` | `CLOSE_ROOM` | H → R | `{}` | Host đóng phòng ngay: relay gửi `ROOM_CLOSED(closed_by_host)` cho mọi peer rồi giải phóng phòng, không chờ `disconnect_grace` |
| `0x0C` | `LEAVE_ROOM` | M → R | `{}` | Thành viên rời hẳn (kể cả khi chưa được duyệt): trả chỗ ngay, host nhận `PEER_LEFT(left, grace_seconds = 0)` |
| `0x0E` | `PING` / `0x0F` `PONG` | client ↔ R | `ts` | Keepalive, đo RTT |

**Ghép đôi & danh tính** (relay chuyển tiếp nguyên văn theo `peer_id`)
| Mã | Tên | Chiều | Payload | Mô tả |
| :--- | :--- | :--- | :--- | :--- |
| `0x10` | `PAKE_MSG` | H ↔ M | binary | Ghép đôi SPAKE2, 4 bước: yêu cầu `mode` (M, 1 B) → `commit` (H, 32 B) → SPAKE2 của thành viên (33 B) → SPAKE2 của host (33 B) ([crypto-spec §3](../security/crypto-spec.md#3-pake-giữa-host-và-từng-thành-viên)) |
| `0x11` | `KEY_CONFIRM` | H ↔ M | binary (MAC) | Xác nhận 2 bên có cùng `pair_key` |
| `0x12` | `IDENTITY_KEY` | M → H | mã hóa `pair_key` | *Tương lai (`mesh`)*: khóa công khai danh tính của thành viên |
| `0x13` | `ROSTER` | H → M | mã hóa `pair_key` | *Tương lai (`mesh`)*: danh sách thành viên + khóa công khai do host xác nhận |

**Truyền file** (O = chủ file; T = đích)
| Mã | Tên | Chiều | Payload | Mô tả |
| :--- | :--- | :--- | :--- | :--- |
| `0x20` | `FILE_ANNOUNCE` | O → R | rõ: `file_id`, `size`, `chunk_size`, `total_chunks`, `targets` | Đăng ký file; relay kiểm tra giới hạn + `send_policy`, ghi nhận `owner_peer`; không chuyển tiếp |
| `0x2A` | `FILE_ANNOUNCE_ACK` | R → O | rõ: `file_id`, `ok`, `code?`, `message?` | O chỉ gửi `MANIFEST` / dữ liệu sau khi `ok = true` |
| `0x21` | `MANIFEST` | O → T | mã hóa bằng khóa cặp O–T: `{files: [...]}` | Danh sách file O mời T nhận |
| `0x22` | `FILE_ACCEPT` | T → O | rõ: `file_id` | T muốn nhận (đã kiểm tra dung lượng) |
| `0x23` | `FILE_REJECT` | T → O | rõ: `file_id`, `reason` | T không nhận |
| `0x24` | `KEY_WRAP` | O → T | `file_id` rõ + `wrap_alg` + `file_key` đã bọc | Cấp khóa file; relay **subscribe T vào `file_id`** sau khi chuyển tiếp |
| `0x25` | `DATA_CHUNK` | O → R → subscriber(s) | `file_id` + `chunk_index` rõ; ciphertext + tag | `peer_id = 0`: broadcast; `peer_id = X`: gửi lại riêng cho X |
| `0x26` | `CHUNK_ACK` | T → O | rõ: `file_id`, `ranges` | ACK gộp (mỗi ~16 chunk hoặc ~200 ms) |
| `0x27` | `RESUME_REQUEST` | T → O | rõ: `file_id`, `missing` | Yêu cầu gửi lại chunk còn thiếu |
| `0x28` | `FILE_DONE` | O → subscriber(s) | `file_id` rõ + SHA-256 mã hóa bằng `file_key` | Chủ file đã gửi hết |
| `0x29` | `FILE_VERIFIED` | T → O | rõ: `file_id`, `ok` | T xác nhận hash khớp |
| `0x30` | `CANCEL` | O hoặc T | rõ: `file_id?`, `reason` | O hủy file (cho mọi đích) / T ngừng nhận (relay unsubscribe T). `DATA_CHUNK` đang trên đường tới sau khi file bị hủy hoặc dừng thì relay lặng lẽ bỏ, không trả `ERROR` |
| `0x3F` | `ERROR` | bất kỳ | rõ: `code`, `message`, `file_id?` | Mã lỗi: [07-limits-and-quota](07-limits-and-quota.md#mã-lỗi) |

> "Khóa cặp O–T": trong `host_only` / `host_and_members` luôn là `pair_key` giữa host và thành viên (một trong hai bên là host). Trong `mesh` (tương lai), giữa 2 thành viên là khóa dẫn xuất từ ECDH khóa danh tính ([crypto-spec](../security/crypto-spec.md#8-tương-lai-khóa-danh-tính-cho-mesh)).
>
> Thông tin accept / reject / tiến độ để dạng rõ vì relay cần để định tuyến và không nhạy cảm. Nội dung, tên file và hash luôn được mã hóa.

## Ánh xạ lên Transport
* **WebTransport:**
  * 1 **bidirectional stream** cho mọi bản tin điều khiển (mọi loại trừ `DATA_CHUNK`).
  * 1 hoặc nhiều **unidirectional stream** cho `DATA_CHUNK`. Mỗi frame tự mô tả (`file_id` + `chunk_index`) nên chunk có thể đến **không theo thứ tự**; bên nhận ghi theo offset.
  * Uni stream **sống suốt phiên** và dùng chung cho mọi file; **không** mở / đóng stream theo từng file và **không đóng (FIN) stream gửi khi phiên còn dùng** — WebKit trên iOS cắt cả kết nối nếu nhận `MAX_STREAM_DATA` muộn cho stream đã gửi FIN ([spike WebTransport](../plan/spikes/2026-12-17-webtransport.md#nguyên-nhân-phiên-wt-chết-trên-ios)). Kết thúc file được báo bằng `FILE_DONE`, không bằng FIN.
* **WebSocket:** mọi frame là 1 binary message trên một kết nối.
* **Khác transport (WT ↔ WS):** relay tách frame từ phía WT và ghép lại vào 1 kết nối WS (và ngược lại); chỉ cần đọc header 12 byte (+ `file_id` với bản tin file).
* **Chunk đến trước `KEY_WRAP`** (do control stream và data stream độc lập): bên nhận giữ tạm tối đa vài MB, phần vượt quá bỏ đi và lấy lại bằng `RESUME_REQUEST`.

## Ví dụ payload

**`JOIN_ROOM`** (thành viên, vào bằng lời mời riêng)
```json
{ "room_code": "4821", "role": "member", "device_name": "iPhone 15", "invite_id": "k3Zp9q" }
```

**`ROOM_JOINED`**
```json
{
  "peer_id": 3,
  "session_token": "b64url-32-bytes",
  "send_policy": "host_and_members",
  "limits": {
    "mode": "normal", "max_file_size": 2147483648, "max_files_per_room": 200,
    "max_room_upload": 5368709120, "max_receivers": 5, "chunk_size": 1048576,
    "idle_ttl_seconds": 900, "disconnect_grace_seconds": 600
  }
}
```

**`FILE_ANNOUNCE`** (host gửi cho 2 thành viên)
```json
{ "file_id": "hex-16-bytes", "size": 734003200, "chunk_size": 1048576, "total_chunks": 700, "targets": [2, 3] }
```

**`FILE_ANNOUNCE`** (thành viên 3 gửi ngược cho host)
```json
{ "file_id": "hex-16-bytes", "size": 5242880, "chunk_size": 1048576, "total_chunks": 5, "targets": [1] }
```

**`DATA_CHUNK`** (payload nhị phân)
```text
| file_id (16 B) | chunk_index (u32 BE) | ciphertext (≤ chunk_size) | tag (16 B) |
```

## Quy tắc kiểm tra (relay)

| Kiểm tra | Hành động khi sai |
| :--- | :--- |
| `version` không hỗ trợ | `ERROR PROTOCOL_VIOLATION`, đóng kết nối |
| `reserved` ≠ 0, bit `flags` lạ, cờ `ENCRYPTED` không khớp loại bản tin | `ERROR PROTOCOL_VIOLATION`, đóng kết nối |
| `length` > giới hạn theo loại bản tin | Đóng kết nối ngay, không đọc payload |
| `msg_type` không biết | `ERROR PROTOCOL_VIOLATION`, bỏ qua frame, **giữ** kết nối |
| Payload sai layout (vd `KEY_CONFIRM` ≠ 32 B, `KEY_WRAP` với `wrap_alg` đã biết mà phần bọc ≠ 60 B, `FILE_DONE` ≠ 64 B) | `ERROR PROTOCOL_VIOLATION`, giữ kết nối |
| `FILE_ANNOUNCE` có `targets` rỗng hoặc `total_chunks ≠ ⌈size / chunk_size⌉`; khoảng chunk chưa sắp xếp / chưa gộp | `ERROR PROTOCOL_VIOLATION` |
| `FILE_ANNOUNCE` đúng định dạng nhưng bị từ chối (`file_id` trùng, `chunk_size` ngoài `[chunk_size_min, chunk_size_max]`, vượt giới hạn file / phòng, `max_concurrent_senders`, `send_policy`) | `FILE_ANNOUNCE_ACK(ok = false, code)` — `code` theo [07-limits-and-quota](07-limits-and-quota.md#mã-lỗi); `targets` trùng lặp được gộp |
| Bản tin đầu tiên không phải `HELLO` hoặc quá 5 s chưa có `HELLO` | Đóng kết nối |
| `JOIN_ROOM(role=host)` thiếu / sai `host_token` | `ERROR PROTOCOL_VIOLATION`, đóng kết nối |
| `JOIN_ROOM` với `invite_id` không còn hiệu lực, hoặc không có `invite_id` khi `shared_code = false` | `ERROR INVITE_INVALID` |
| Thành viên gửi bản tin chỉ host được gửi (`PEER_APPROVE`, `KICK`, `LOCK_ROOM`, `INVITE_UPDATE`, `CLOSE_ROOM`, `ROSTER`) | `ERROR PROTOCOL_VIOLATION`, kick |
| Thành viên chưa được duyệt gửi bản tin ngoài `HELLO`, `PAKE_MSG`, `KEY_CONFIRM`, `PING` | `ERROR PROTOCOL_VIOLATION` |
| Thành viên chưa được duyệt gửi `PAKE_MSG` / `KEY_CONFIRM` có payload > 64 B, hoặc quá `room.max_pairing_frames` frame ghép đôi | Đóng kết nối (không chuyển cho host) |
| `FILE_ANNOUNCE` có `targets` vi phạm `send_policy` (vd thành viên gửi cho thành viên khác trong MVP), đích không ở trong phòng / chưa duyệt / là chính chủ file | `FILE_ANNOUNCE_ACK(ok = false, POLICY_VIOLATION)` |
| Bản tin file từ peer không phải chủ file (`MANIFEST`, `KEY_WRAP`, `DATA_CHUNK`, `FILE_DONE`) | `ERROR PROTOCOL_VIOLATION` |
| `KEY_WRAP` / `MANIFEST` tới peer không nằm trong `targets` (`MANIFEST` không có `file_id` dạng rõ: đích phải thuộc `targets` của ít nhất một file của người gửi) | `ERROR POLICY_VIOLATION` |
| Phản hồi file (`FILE_ACCEPT`, `FILE_REJECT`, `CHUNK_ACK`, `RESUME_REQUEST`, `FILE_VERIFIED`) từ peer không thuộc `targets` | `ERROR POLICY_VIOLATION` |
| `DATA_CHUNK` có phần mã hóa dài hơn `chunk_size + 16` | `ERROR PROTOCOL_VIOLATION` |
| Bản tin chưa đúng trạng thái (vd `DATA_CHUNK` trước `FILE_ANNOUNCE_ACK`) | `ERROR PROTOCOL_VIOLATION` |
| `chunk_index ≥ total_chunks`, `file_id` lạ | `ERROR PROTOCOL_VIOLATION` |
| JSON sai schema / quá kích thước | `ERROR PROTOCOL_VIOLATION` |

## Quản lý phiên bản

* `version` trong header tăng khi **thay đổi không tương thích** (layout header, ngữ nghĩa bản tin).
* Thêm `msg_type` mới hoặc thêm trường JSON tùy chọn **không** tăng version; bên nhận **bỏ qua** trường JSON không biết, và trả `ERROR` cho `msg_type` không biết.
* `HELLO` mang `capabilities` (vd `["wt", "ws", "resume", "invites", "member-send"]`; tương lai `"mesh"`) để bật tính năng dần.
* Bật `mesh` sau này chỉ cần: relay chấp nhận `send_policy = "mesh"`, client hiện thực `IDENTITY_KEY` / `ROSTER` và `wrap_alg = 0x02` — **header và các bản tin hiện có giữ nguyên**.
* Mọi thay đổi protocol phải cập nhật **cùng một PR**: tài liệu này, `protocol/test-vectors`, codec Rust và codec TS ([code-conventions](../conventions/code-conventions.md#6-thay-đổi-protocol)).

## Test vectors

`protocol/test-vectors/frames.json` — sinh bằng `scripts/gen-frame-vectors.py` (viết độc lập với cả hai codec, không sửa tay):

* `valid[]`: `name`, `hex` (frame đầy đủ), `decoded` (`msg_type`, `flags`, `peer_id`, `payload`). Payload nhị phân phải mã hóa lại **giống từng byte**; payload JSON so theo giá trị (thứ tự khóa / khoảng trắng không chuẩn hóa).
* `invalid[]`: `name`, `hex`, `stage`, `error`. `stage = "frame"`: lỗi framing → đóng kết nối; `stage = "message"`: frame hợp lệ nhưng payload sai → trả `ERROR`, giữ kết nối. `error` là mã ổn định dùng chung cho Rust / TS (`unsupported_version`, `length_exceeds_limit`, `invalid_payload`, ...).

Cả hai codec chạy chung bộ vector trong CI; CI cũng sinh lại vector và báo lỗi nếu khác bản đã commit.
