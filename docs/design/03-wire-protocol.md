# 03 — Wire Protocol

> Trạng thái: **Draft v0.1** · Protocol version: `0x01` · Nguồn chân lý cho cả `crates/qqs-protocol` và `web/src/core/protocol`.
>
> REST API, endpoint kết nối, schema đầy đủ và hướng dẫn gửi dữ liệu từng bước: [09-api-and-data-flow](09-api-and-data-flow.md).

Một lớp framing nhị phân dùng chung cho **WebTransport** (luồng byte) và **WebSocket** (mỗi frame = 1 binary message).

## Header frame (12 byte, big-endian)
| Trường | Kích thước | Mô tả |
| :--- | :--- | :--- |
| `version` | 1 B | `0x01` |
| `msg_type` | 1 B | loại bản tin (bảng dưới) |
| `flags` | 1 B | bit0 = `ENCRYPTED`; các bit khác dự phòng |
| `reserved` | 1 B | `0x00` |
| `length` | 4 B (u32) | độ dài `payload` tính bằng byte |
| `peer_id` | 4 B (u32) | định tuyến (xem *Quy tắc định tuyến* bên dưới) |
| `payload` | `length` B | nội dung |

* Trường `length` **bắt buộc** để tách frame trên stream của WebTransport.
* Relay từ chối frame có `length` vượt giới hạn (`chunk_size + 64` B cho `DATA_CHUNK`, `64 KiB` cho bản tin điều khiển) và đóng kết nối.

## Quy tắc định tuyến `peer_id`
| Chiều | Ý nghĩa `peer_id` |
| :--- | :--- |
| Host → relay | **Đích đến.** `0` = gửi cho relay (bản tin relay xử lý) hoặc **broadcast tới mọi subscriber** của `file_id` (với `DATA_CHUNK`, `FILE_DONE`); `X` = chỉ gửi cho người nhận X. |
| Receiver → relay | Bỏ qua (client đặt `0`). Relay luôn chuyển cho host, trừ bản tin relay tự xử lý. |
| Relay → client | **Nguồn.** `0` = relay, `1` = host, `X` = người nhận X. |

* Mọi bản tin gắn với một file có **`file_id` 16 B dạng rõ ở đầu payload** để relay định tuyến / kiểm tra mà không cần giải mã.

## Danh sách `msg_type`

**Phiên & phòng** (payload JSON dạng rõ)
| Mã | Tên | Chiều | Payload | Mô tả |
| :--- | :--- | :--- | :--- | :--- |
| `0x01` | `HELLO` | client ↔ relay | `protocol_version`, `capabilities` | Bản tin đầu tiên, thỏa thuận phiên bản |
| `0x02` | `JOIN_ROOM` | client → relay | `room_code`, `role`, `device_name`, `host_token?`, `session_token?` | Vào phòng; `host_token` bắt buộc khi `role = host`; có `session_token` = reconnect |
| `0x03` | `ROOM_JOINED` | relay → client | `peer_id`, `session_token`, `limits` | Xác nhận, cấp token reconnect, báo giới hạn áp dụng |
| `0x04` | `PEER_JOINED` | relay → host | `peer_id`, `device_name` | Có người nhận vào phòng / kết nối lại |
| `0x05` | `PEER_LEFT` | relay → host | `peer_id`, `reason`, `grace_seconds` | Người nhận rời / mất kết nối |
| `0x06` | `PEER_APPROVE` | host → relay → X | `approved` | Host duyệt / từ chối người nhận X |
| `0x07` | `KICK` | host → relay | `peer_id`, `reason` | Đuổi người nhận khỏi phòng |
| `0x08` | `LOCK_ROOM` | host → relay | `locked` | Khóa / mở nhận người mới |
| `0x09` | `ROOM_CLOSED` | relay → receiver | `reason` | Host rời phòng quá thời gian ân hạn |
| `0x0E` | `PING` / `0x0F` `PONG` | client ↔ relay | `ts` | Keepalive, đo RTT |

**Ghép đôi** (relay chuyển tiếp nguyên văn theo `peer_id`)
| Mã | Tên | Payload | Mô tả |
| :--- | :--- | :--- | :--- |
| `0x10` | `PAKE_MSG` | binary | Bản tin giao thức PAKE |
| `0x11` | `KEY_CONFIRM` | binary (MAC) | Xác nhận 2 bên có cùng `pair_key` |

**Truyền file**
| Mã | Tên | Chiều | Payload | Mô tả |
| :--- | :--- | :--- | :--- | :--- |
| `0x20` | `FILE_ANNOUNCE` | host → relay | rõ: `file_id`, `size`, `chunk_size`, `total_chunks` | Đăng ký file với relay để kiểm tra giới hạn; relay không chuyển tiếp |
| `0x2A` | `FILE_ANNOUNCE_ACK` | relay → host | rõ: `file_id`, `ok`, `code?`, `message?` | Kết quả kiểm tra giới hạn; host chỉ gửi `MANIFEST` / dữ liệu sau khi `ok = true` |
| `0x21` | `MANIFEST` | host → X | mã hóa `pair_key[X]`: danh sách `{file_id, name, size, mime, last_modified, chunk_size, total_chunks}` | Danh sách file cho người nhận X |
| `0x22` | `FILE_ACCEPT` | X → host | rõ: `file_id` | X muốn nhận file (đã kiểm tra dung lượng trống) |
| `0x23` | `FILE_REJECT` | X → host | rõ: `file_id`, `reason` | X không nhận file |
| `0x24` | `KEY_WRAP` | host → X | `file_id` rõ + `file_key` bọc bằng `pair_key[X]` | Cấp khóa file; relay **subscribe X vào `file_id`** sau khi chuyển tiếp |
| `0x25` | `DATA_CHUNK` | host → relay → subscriber(s) | `file_id` 16 B + `chunk_index` 4 B rõ; ciphertext + tag 16 B | `peer_id = 0`: broadcast; `peer_id = X`: gửi lại riêng cho X |
| `0x26` | `CHUNK_ACK` | X → host | rõ: `file_id`, `ranges` đã nhận | ACK gộp (mỗi ~N chunk hoặc ~200 ms) |
| `0x27` | `RESUME_REQUEST` | X → host | rõ: `file_id`, `missing`: danh sách khoảng `[start, end)` | Yêu cầu gửi lại chunk còn thiếu |
| `0x28` | `FILE_DONE` | host → subscriber(s) | `file_id` rõ + SHA-256 mã hóa bằng `file_key` | Host đã gửi hết file |
| `0x29` | `FILE_VERIFIED` | X → host | rõ: `file_id`, `ok` | X xác nhận hash khớp |
| `0x30` | `CANCEL` | host hoặc X | rõ: `file_id?`, `reason` | Host hủy file (cho tất cả) / X ngừng nhận (relay unsubscribe X) |
| `0x3F` | `ERROR` | bất kỳ | rõ: `code`, `message`, `file_id?` | Lỗi từ peer hoặc relay (mã lỗi: [07-limits-and-quota](07-limits-and-quota.md#mã-lỗi)) |

> Thông tin accept / reject / tiến độ để dạng rõ vì relay cần để định tuyến và không nhạy cảm. Nội dung, tên file và hash luôn được mã hóa.

## Ánh xạ lên Transport
* **WebTransport:**
  * 1 **bidirectional stream** cho mọi bản tin điều khiển (mọi loại trừ `DATA_CHUNK`).
  * 1 hoặc nhiều **unidirectional stream** cho `DATA_CHUNK`. Mỗi frame tự mô tả (`file_id` + `chunk_index`) nên chunk có thể đến **không theo thứ tự**; bên nhận ghi theo offset.
* **WebSocket:** mọi frame là 1 binary message trên một kết nối.
* **Khác transport (WT ↔ WS):** relay tách frame từ phía WT và ghép lại vào 1 kết nối WS (và ngược lại); chỉ cần đọc header 12 byte (+ `file_id` với bản tin file).
* **Chunk đến trước `KEY_WRAP`** (do control stream và data stream độc lập): người nhận giữ tạm tối đa vài MB, phần vượt quá bỏ đi và lấy lại bằng `RESUME_REQUEST`.

## Ví dụ payload

**`JOIN_ROOM`** (receiver, lần đầu)
```json
{ "room_code": "4821", "role": "receiver", "device_name": "iPhone của Lan" }
```

**`ROOM_JOINED`**
```json
{
  "peer_id": 3,
  "session_token": "b64url-32-bytes",
  "limits": { "max_file_size": 2147483648, "max_receivers": 5, "mode": "normal" }
}
```

**`FILE_ANNOUNCE`** (host → relay)
```json
{ "file_id": "hex-16-bytes", "size": 734003200, "chunk_size": 1048576, "total_chunks": 700 }
```

**`DATA_CHUNK`** (payload nhị phân)
```text
| file_id (16 B) | chunk_index (u32 BE) | ciphertext (≤ chunk_size) | tag (16 B) |
```

## Quy tắc kiểm tra (relay)

| Kiểm tra | Hành động khi sai |
| :--- | :--- |
| `version` không hỗ trợ | `ERROR PROTOCOL_VIOLATION`, đóng kết nối |
| `length` > giới hạn theo loại bản tin | đóng kết nối ngay, không đọc payload |
| Bản tin chưa đúng trạng thái (vd `DATA_CHUNK` trước `FILE_ANNOUNCE`) | `ERROR PROTOCOL_VIOLATION` |
| Receiver gửi bản tin chỉ host được gửi (`KICK`, `KEY_WRAP`, `DATA_CHUNK`, ...) | `ERROR PROTOCOL_VIOLATION`, kick |
| `JOIN_ROOM(role=host)` thiếu / sai `host_token` | `ERROR PROTOCOL_VIOLATION`, đóng kết nối |
| Bản tin đầu tiên không phải `HELLO` hoặc quá 5 s chưa có `HELLO` | Đóng kết nối |
| `chunk_index ≥ total_chunks`, `file_id` lạ | `ERROR PROTOCOL_VIOLATION` |
| JSON sai schema / trường lạ quá kích thước | `ERROR PROTOCOL_VIOLATION` |

## Quản lý phiên bản

* `version` trong header tăng khi **thay đổi không tương thích** (layout header, ngữ nghĩa bản tin).
* Thêm `msg_type` mới hoặc thêm trường JSON tùy chọn **không** tăng version; bên nhận **bỏ qua** trường JSON không biết, và trả `ERROR` cho `msg_type` không biết.
* `HELLO` mang `capabilities` (vd `["wt", "ws", "resume", "multi-receiver"]`) để bật tính năng dần.
* Mọi thay đổi protocol phải cập nhật **cùng một PR**: tài liệu này, `protocol/test-vectors`, codec Rust và codec TS ([code-conventions](../conventions/code-conventions.md#6-thay-đổi-protocol)).

## Test vectors

`protocol/test-vectors/*.json` — mỗi vector gồm `name`, `hex` (frame đầy đủ), `decoded` (cấu trúc mong đợi). Cả hai codec chạy chung bộ vector trong CI để đảm bảo tương thích byte-by-byte.
