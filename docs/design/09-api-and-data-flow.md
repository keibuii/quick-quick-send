# 09 — API & Cách gửi dữ liệu

> Trạng thái: **Accepted v1.0** (sau Giai đoạn 0, 2026-12-17) · Liên quan: [03-wire-protocol](03-wire-protocol.md), [04-transfer-and-resume](04-transfer-and-resume.md), [crypto-spec](../security/crypto-spec.md), [07-limits-and-quota](07-limits-and-quota.md)
>
> Tài liệu này là **hướng dẫn tích hợp**: client gọi API nào, mở kết nối ra sao, gửi / nhận từng bản tin theo thứ tự nào. Định nghĩa gốc của header và danh sách `msg_type` nằm ở [03-wire-protocol](03-wire-protocol.md).

## 1. Tổng quan bề mặt API

| Loại | Endpoint | Dùng cho |
| :--- | :--- | :--- |
| REST | `GET  /api/v1/limits` | Giới hạn & chế độ ngân sách hiện hành (UI kiểm tra file trước khi tạo phòng) |
| REST | `POST /api/v1/rooms` | Host tạo phòng, nhận `room_code`, `host_token` |
| REST | `POST /api/v1/rooms/{code}/seat` | App mở lại: hỏi chỗ trong phòng cũ còn được giữ không |
| WebTransport | `https://relay.<domain>/v1/wt` | Kết nối thời gian thực, có điều kiện (`wt_mode`, ADR-0009) |
| WebSocket | `wss://relay.<domain>/v1/ws` (subprotocol `qqs.v1`) | Kết nối thời gian thực (mặc định) |
| Vận hành | `GET /healthz`, `GET /metrics` | Healthcheck công khai; metrics chỉ cho mạng nội bộ / token |

* WebSocket mở bằng **HTTP/1.1 Upgrade** (RFC 6455, `GET` → `101`), mỗi client một kết nối TCP riêng. Relay **không** bật WebSocket qua HTTP/2 (RFC 8441): mỗi client chỉ có 1 WS nên không lợi gì từ việc dùng chung kết nối, còn flow-control của HTTP/2 thêm một chỗ có thể giới hạn tốc độ. REST vẫn có thể dùng HTTP/2.
* Mọi endpoint chỉ qua HTTPS / HTTP/3. Relay kiểm tra header `Origin` của REST, WS và WT với `server.allowed_origins` (so khớp chính xác, không phân biệt hoa thường); thiếu `Origin` cũng bị từ chối (`403 ORIGIN_NOT_ALLOWED`, WT trả 403), trừ REST `GET` (hiện chỉ có `/limits`, dữ liệu công khai, chỉ đọc): trình duyệt không gửi `Origin` với `GET` khi web và relay chung một origin. REST trả header CORS cho origin hợp lệ và trả lời preflight `OPTIONS`.
* **Không có** API tra cứu phòng theo mã (`GET /rooms/{code}`) để tránh dò phòng; người nhận vào phòng trực tiếp bằng `JOIN_ROOM`. `POST /rooms/{code}/seat` không cho biết gì hơn một `JOIN_ROOM` bị từ chối và dùng chung rate limit với nó.

## 2. REST API

### Định dạng lỗi chung

```json
{ "code": "RATE_LIMITED", "message": "Too many rooms created", "retry_after": 120 }
```

| HTTP | `code` | Ghi chú |
| :--- | :--- | :--- |
| 400 | `PROTOCOL_VIOLATION`, `POLICY_NOT_SUPPORTED` | Body sai schema / `send_policy` chưa hỗ trợ |
| 403 | `ORIGIN_NOT_ALLOWED` | `Origin` không nằm trong danh sách cho phép |
| 429 | `RATE_LIMITED`, `IP_QUOTA_EXCEEDED` | Kèm header `Retry-After` |
| 503 | `SERVER_BUSY`, `BUDGET_EXHAUSTED` | Kèm header `Retry-After` |

### `GET /api/v1/limits`

```json
{
  "mode": "normal",
  "max_file_size": 2147483648,
  "max_files_per_room": 200,
  "max_room_upload": 5368709120,
  "max_receivers": 5,
  "chunk_size": 1048576,
  "idle_ttl_seconds": 900,
  "disconnect_grace_seconds": 600,
  "protocol_versions": [1]
}
```

`mode`: `normal` | `saver` | `paused`. Cache phía client tối đa 60 s. `idle_ttl_seconds` và `disconnect_grace_seconds` là `room.idle_ttl` và `room.disconnect_grace`, để giao diện nói đúng số phút.

### `POST /api/v1/rooms`

Request:
```json
{ "send_policy": "host_and_members", "shared_code": true }
```

| Trường | Mặc định | Ghi chú |
| :--- | :--- | :--- |
| `send_policy` | `host_and_members` | `host_only` \| `host_and_members`; `mesh` → `400 POLICY_NOT_SUPPORTED` (chưa hỗ trợ) |
| `shared_code` | `true` | `false` = chỉ nhận người có lời mời riêng |

Tên thiết bị của host không gửi ở đây mà gửi trong `JOIN_ROOM`; trường lạ trong body bị bỏ qua. Body tối đa 4 KiB; JSON sai → `400 PROTOCOL_VIOLATION`; hết `capacity.max_rooms` → `503 SERVER_BUSY` kèm `Retry-After`; tạo phòng quá nhanh (`per_ip.room_create_rate`) → `429 RATE_LIMITED`; mạng của người tạo đã có `per_ip.max_open_rooms` phòng đang mở → `429 IP_QUOTA_EXCEEDED`; ngân sách ở chế độ tạm dừng → `503 BUDGET_EXHAUSTED`. `limits` trong phản hồi (và trong `ROOM_JOINED`) là giới hạn của chế độ ngân sách lúc tạo phòng; `GET /api/v1/limits` trả giới hạn của chế độ hiện hành.

Response `201 Created`:
```json
{
  "room_code": "4821",
  "host_token": "b64url-32-bytes",
  "expires_at": "2026-12-17T10:15:00Z",
  "endpoints": {
    "ws": "wss://relay.example.com/v1/ws"
  },
  "wt_mode": "off",
  "send_policy": "host_and_members",
  "limits": { "mode": "normal", "max_file_size": 2147483648, "max_files_per_room": 200, "max_room_upload": 5368709120, "max_receivers": 5, "chunk_size": 1048576, "idle_ttl_seconds": 900, "disconnect_grace_seconds": 600 }
}
```

* `wt_mode` lấy từ `transport.wt_mode`; khi `off`, relay bỏ `endpoints.wt`. Client chọn transport theo [06-web-client §3](06-web-client.md#3-transportadapter).
* `host_token` (256-bit ngẫu nhiên) **bắt buộc** trong `JOIN_ROOM` với `role = "host"`; chỉ người tạo phòng có token này → không ai khác chiếm vai trò host được bằng `room_code`.
* `expires_at` = thời điểm hết `idle_ttl`: nếu tới lúc đó chưa có thành viên nào vào phòng (kể cả khi host chưa kết nối realtime) thì phòng bị đóng và `room_code` được thu hồi.
* PIN 6 số, secret QR và secret của lời mời **do client host tự sinh**, không có trong request / response.

### `POST /api/v1/rooms/{code}/seat`

App bị tắt rồi mở lại hỏi xem còn quay lại phòng được không, **trước khi** mời người dùng quay lại. Chỉ hỏi: không gắn kết nối, không gia hạn `disconnect_grace`.

Request:
```json
{ "session_token": "b64url-32-bytes" }
```

Response `200 OK`:
```json
{ "seat": "held" }
```

| `seat` | Nghĩa |
| :--- | :--- |
| `held` | Chỗ còn giữ: `JOIN_ROOM` kèm `session_token` sẽ vào lại được |
| `lost` | Phòng có mã này đang mở nhưng token không có chỗ (vắng mặt quá `disconnect_grace`, đã rời, bị kick, hoặc mã đã cấp cho phòng khác) |
| `closed` | Không có phòng nào mang mã này |

Mỗi lần hỏi tính là một lần vào phòng của `per_ip.join_rate`, và `closed` tính vào `capacity.failed_lookup_rate` (vượt một trong hai → `429 RATE_LIMITED`); body sai → `400 PROTOCOL_VIOLATION`.

### Lời mời riêng (không có REST riêng)

Lời mời được quản lý qua kết nối realtime để không phải lộ secret cho relay:
1. Host sinh `invite_id` + `invite_secret`, gửi `INVITE_UPDATE {add: [invite_id]}`.
2. Link gửi cho người nhận: `https://<app>/r/<room_code>?i=<invite_id>#k=<invite_secret>` (secret nằm trong `#fragment`).
3. Sau khi người đó ghép đôi thành công (hoặc host hủy): `INVITE_UPDATE {remove: [invite_id]}`.

## 3. Kết nối realtime

### 3.1 Mở kết nối

```mermaid
sequenceDiagram
    participant C as Client
    participant R as Relay
    C->>R: WS upgrade /v1/ws, subprotocol qqs.v1 (hoặc WT CONNECT /v1/wt nếu được phép)
    C->>R: [WT] mở bidirectional stream đầu tiên = control stream
    C->>R: HELLO {protocol_version, capabilities, client}
    R-->>C: HELLO {protocol_version, capabilities, server}
    C->>R: JOIN_ROOM {...}
    alt hợp lệ
        R-->>C: ROOM_JOINED {peer_id, session_token, limits}
    else lỗi
        R-->>C: ERROR {code, message}
    end
```

* `HELLO` phải là bản tin đầu tiên, trong 5 s sau khi kết nối; nếu không relay đóng kết nối.
* Client chạy TransportAdapter: WS mặc định, WT chỉ khi đủ điều kiện của ADR-0009 ([06-web-client](06-web-client.md#3-transportadapter)).

### 3.2 Sử dụng stream

| Transport | Bản tin điều khiển | `DATA_CHUNK` |
| :--- | :--- | :--- |
| WebTransport | Bidirectional stream đầu tiên client mở | Host mở 1–4 **unidirectional stream** tới relay; relay mở uni stream tới từng người nhận. Frame nối tiếp nhau trên stream, tách bằng `length` |
| WebSocket | Mỗi frame = 1 binary message | Cùng kết nối, mỗi frame = 1 binary message. Text message → đóng kết nối |

### 3.3 Keepalive & timeout

* Client gửi `PING {ts}` mỗi 15 s khi không có lưu lượng; relay trả `PONG {ts}`.
* Không nhận gì trong 30 s → coi như mất kết nối → reconnect ([§7](#7-mất-kết-nối--reconnect)).

## 4. Quy ước mã hóa dữ liệu

| Kiểu | Trong JSON | Trong payload nhị phân |
| :--- | :--- | :--- |
| `file_id` | chuỗi hex 32 ký tự thường | 16 byte |
| Số nguyên (size, index) | number (≤ 2⁵³) | big-endian (`u32` / `u64`) |
| Token, khóa, dữ liệu nhị phân | base64url không padding | byte thô |
| Khoảng chunk | `[[start, end], ...]`, `end` không bao gồm, đã gộp & sắp xếp | — |
| Thời gian | ISO 8601 UTC (REST), ms epoch (`PING`) | — |

* Payload JSON: UTF-8, không BOM, tối đa `control_frame_max` (64 KiB).
* Bên nhận **bỏ qua** trường JSON không biết (tương thích tiến).

## 5. Schema bản tin

### 5.1 Bản tin JSON

```ts
// Phiên & phòng
type Hello        = { protocol_version: 1; capabilities: string[]; client?: string; server?: string };
type SendPolicy   = 'host_only' | 'host_and_members' | 'mesh';   // 'mesh': tương lai
type JoinRoom     = { room_code: string; role: 'host' | 'member'; device_name: string;
                      host_token?: string;      // bắt buộc khi role = 'host'
                      invite_id?: string;       // khi vào bằng lời mời riêng
                      session_token?: string }; // có = reconnect
type RoomJoined   = { peer_id: number; session_token: string; limits: Limits; send_policy: SendPolicy;
                      members?: number[];        // chỉ host: thành viên còn giữ chỗ
                      idle_seconds_left?: number };  // chỉ host, khi chưa có ai vào phòng
type PeerJoined   = { peer_id: number; device_name: string; invite_id?: string; reconnect: boolean };
type PeerLeft     = { peer_id: number; reason: 'left' | 'disconnected' | 'kicked'; grace_seconds: number };
type PeerApprove  = { approved: boolean };             // header.peer_id = thành viên được duyệt
type Kick         = { peer_id: number; reason?: string };
type LockRoom     = { locked: boolean };
type RoomClosed   = { reason: 'host_left' | 'expired' | 'quota' | 'closed_by_host' };
type InviteUpdate = { add?: string[]; remove?: string[]; shared_code?: boolean };
type CloseRoom    = Record<string, never>;             // {} — chỉ host, đóng phòng ngay
type LeaveRoom    = Record<string, never>;             // {} — chỉ thành viên, trả chỗ ngay
type Ping         = { ts: number };

// Truyền file
type FileAnnounce    = { file_id: string; size: number; chunk_size: number; total_chunks: number;
                         targets: number[] };   // peer_id đích; thành viên trong MVP chỉ được [1]
type FileAnnounceAck = { file_id: string; ok: true } | { file_id: string; ok: false; code: string; message: string };
type FileAccept      = { file_id: string };
type FileReject      = { file_id: string; reason: 'user' | 'insufficient_storage' | 'unsupported' };
type ChunkAck        = { file_id: string; ranges: [number, number][] };
type ResumeRequest   = { file_id: string; missing: [number, number][] };
type FileVerified    = { file_id: string; ok: boolean };
type Cancel          = { file_id?: string; reason: string };
type ErrorMsg        = { code: string; message: string; file_id?: string; retry_after?: number };

// Nội dung MANIFEST sau khi giải mã
type Manifest = { files: { file_id: string; name: string; size: number; mime: string;
                           last_modified: number; chunk_size: number; total_chunks: number }[] };
```

Relay không đọc được MANIFEST nên không kiểm tra nó khớp `FILE_ANNOUNCE`. Đích tự kiểm tra trước khi hiện lời mời nhận file:

* tối đa 50 file mỗi bản tin;
* `chunk_size` đúng bằng `limits.chunk_size`, `size ≤ limits.max_file_size`, `total_chunks = ⌈size / chunk_size⌉`;
* tổng số file đang chờ từ một người gửi `< limits.max_files_per_room`;
* `name` bỏ đường dẫn, ký tự điều khiển, ký tự định dạng (vô hình, đổi chiều chữ) và ký tự xuống dòng Unicode, tối đa 255 ký tự (cắt mà vẫn giữ đuôi file, không cắt đôi ký tự).

File sai một trong các điều trên bị bỏ qua, không báo lại. `limits` trong `ROOM_JOINED` cũng bị chặn trên (`chunk_size ≤ 4 MiB`, `max_files_per_room ≤ 1000`, `max_receivers ≤ 64`), vì relay không đáng tin. `KEY_WRAP` không mở được bằng `pair_key` bị bỏ qua (chỉ relay mới tạo được nó) chứ không làm hỏng file; `wrap_alg` lạ thì đích từ chối file.

### 5.2 Bản tin nhị phân (cờ `ENCRYPTED` = 1 trừ `PAKE_MSG`, `KEY_CONFIRM`)

| Bản tin | Layout payload |
| :--- | :--- |
| `PAKE_MSG` | Theo thứ tự: thành viên `mode (1: 0x01 = PIN, 0x02 = QR mã chung, 0x03 = lời mời riêng)`; host `commit (32)`; thành viên `spake2 (33)`; host `spake2 (33)` ([crypto-spec §3](../security/crypto-spec.md#3-pake-giữa-host-và-từng-thành-viên)) |
| `KEY_CONFIRM` | `mac (32)` |
| `MANIFEST` | `nonce (12) ‖ ciphertext ‖ tag (16)` — khóa cặp chủ file – đích |
| `KEY_WRAP` | `file_id (16) ‖ wrap_alg (1: 0x01 = pair_key; 0x02 = member_key, tương lai) ‖ nonce (12) ‖ wrapped_file_key (32) ‖ tag (16)` |
| `IDENTITY_KEY`, `ROSTER` | *Tương lai (`mesh`)* — [crypto-spec §8](../security/crypto-spec.md#8-tương-lai-khóa-danh-tính-cho-mesh) |
| `DATA_CHUNK` | `file_id (16) ‖ chunk_index (u32 BE) ‖ ciphertext (≤ chunk_size) ‖ tag (16)` |
| `FILE_DONE` | `file_id (16) ‖ encrypted_sha256 (32) ‖ tag (16)` |

Nonce, AAD và khóa của từng loại: [crypto-spec](../security/crypto-spec.md).

### 5.3 Ví dụ frame `DATA_CHUNK` đầy đủ (chunk 1 MiB, broadcast)

```text
01                 version = 1
25                 msg_type = DATA_CHUNK
01                 flags = ENCRYPTED
00                 reserved
00 10 00 24        length = 16 + 4 + 1048576 + 16 = 1 048 612
00 00 00 00        peer_id = 0 (broadcast)
9f3c…(16 byte)     file_id
00 00 00 07        chunk_index = 7
…                  ciphertext (1 048 576 byte) + tag (16 byte)
```

## 6. Cách gửi dữ liệu — từng bước

### 6.1 Phía host

```mermaid
flowchart TD
    S1["1 · GET /api/v1/limits<br/>kiểm tra file đã chọn (size, số lượng), chặn ngay nếu vượt"]
    S2["2 · POST /api/v1/rooms → room_code, host_token<br/>client sinh PIN + secret QR, hiển thị mã và QR<br/>(tùy chọn) Thêm người nhận → INVITE_UPDATE, gửi link riêng"]
    S3["3 · Kết nối + HELLO + JOIN_ROOM(role=host, host_token)"]
    S4["4 · Mỗi PEER_JOINED(X): PAKE_MSG ⇄ → KEY_CONFIRM ⇄<br/>hiển thị tên (lời mời / tự khai) + SAS → Duyệt → PEER_APPROVE(peer_id=X)<br/>vào bằng lời mời → INVITE_UPDATE(remove)"]
    S5["5 · Mỗi file: sinh file_id, file_key → FILE_ANNOUNCE(targets)<br/>chờ FILE_ANNOUNCE_ACK(ok)"]
    S6["6 · MANIFEST (mã hóa bằng pair_key của X)<br/>cho từng đích (≤ 50 file mỗi bản tin)"]
    S7["7 · Mỗi FILE_ACCEPT(X, file_id): KEY_WRAP(peer_id=X)<br/>bắt đầu / tiếp tục vòng gửi của file"]
    S8["8 · Vòng gửi (6.2), song song xử lý<br/>CHUNK_ACK, RESUME_REQUEST, FILE_VERIFIED"]
    S9["9 · Hết chunk → FILE_DONE(peer_id=0)<br/>giữ file tới khi mọi subscriber FILE_VERIFIED / rời / phòng đóng"]
    S1 --> S2 --> S3 --> S4 --> S5 --> S6 --> S7 --> S8 --> S9
    S4 -. "người nhận mới" .-> S5
```

### 6.2 Vòng gửi một file (chạy trong `transfer.worker`)

```ts
async function sendFile(ctx: SendContext, f: OutgoingFile, signal: AbortSignal) {
  const hasher = await createSHA256();                         // hash-wasm, cập nhật theo thứ tự
  for (let i = 0; i < f.totalChunks && !signal.aborted; i++) {
    const plain = await readChunk(f.file, i, f.chunkSize);     // File.slice(...).arrayBuffer()
    hasher.update(plain);
    await sendChunk(ctx, f, i, plain, /* peerId */ 0);          // broadcast
    await drainResends(ctx, f, /* budget */ 2);                 // tối đa 2 chunk gửi lại / 1 chunk live
  }
  f.sha256 = hasher.digest('binary');
  await ctx.transport.sendControl(encodeFileDone(f));          // peer_id = 0
  while (!signal.aborted && !f.allSettled()) {                 // chỉ còn phục vụ gửi lại
    await drainResends(ctx, f, Infinity);
    await f.nextEvent();                                       // RESUME_REQUEST / FILE_VERIFIED / PEER_LEFT
  }
}

async function sendChunk(ctx: SendContext, f: OutgoingFile, i: number, plain: Uint8Array, peerId: number) {
  const ct = await crypto.subtle.encrypt(
    { name: 'AES-GCM', iv: chunkNonce(i), additionalData: chunkAad(f.fileId, i, f.totalChunks) },
    f.fileKey, plain);
  const frame = encodeFrame({ type: MsgType.DATA_CHUNK, flags: Flags.ENCRYPTED, peerId,
                              payload: concat(f.fileId, u32be(i), new Uint8Array(ct)) });
  await ctx.transport.sendData(frame);                         // chờ nếu transport đang đầy
}
```

* **Gửi lại:** `RESUME_REQUEST(X)` đưa các khoảng `missing` vào hàng đợi `f.resends` (gộp trùng). `drainResends` đọc lại chunk từ file, mã hóa lại (ciphertext giống hệt nhờ nonce tất định) và gửi với `peerId = X`. Chunk gửi lại **không** cập nhật hasher.
* **Khi nào bắt đầu phát:** phải có ít nhất một đích đã đồng ý, **và** một trong ba: mọi đích trong `targets` đã trả lời (đồng ý / từ chối / rời phòng); hết 30 s kể từ lần đồng ý đầu tiên (`ACCEPT_WAIT_MS`); chủ file bấm "Gửi luôn". Ai đồng ý trước lúc phát thì dùng chung một lần upload, ai đồng ý sau thì phải gửi bù riêng. Một đích thì không có bước chờ.
* **Thứ tự:** mỗi lúc chỉ phát live **một** file, các file sau xếp hàng (phần gửi bù không chặn hàng đợi). Mọi đích từ chối / rời trước khi phát xong → `CANCEL` để trả chỗ `max_concurrent_senders`.
* **Người accept muộn:** chỉ cần `KEY_WRAP` (kèm `FILE_DONE` nếu đã phát xong) rồi để họ tự `RESUME_REQUEST` phần còn thiếu.
* **Người được duyệt sau `FILE_ANNOUNCE`:** không nằm trong `targets` (relay chỉ nhận đích đã duyệt), nên host phải mời lại file cho họ bằng một `FILE_ANNOUNCE` mới.
* **Hủy:** `CANCEL {file_id}` → dừng vòng gửi, relay hủy subscription của file.

### 6.3 Backpressure phía client

| Transport | Cách chờ trong `sendData` |
| :--- | :--- |
| WebTransport | `await writer.ready` rồi `writer.write(frame)`; luân phiên giữa 1–4 uni stream |
| WebSocket | Trước khi gửi, chờ tới khi `ws.bufferedAmount < 4 MiB` (poll 10–20 ms); sau đó `ws.send(frame)` |

Chỉ đọc chunk tiếp theo sau khi `sendData` trả về → bộ nhớ trình duyệt giữ ở mức vài MB bất kể kích thước file. Khi relay điều tiết băng thông (token bucket), áp lực truyền ngược về đây một cách tự nhiên.

### 6.4 Phía thành viên nhận file

```mermaid
flowchart TD
    R1["1 · Mở link / QR (hoặc nhập mã) → room_code, invite_id?<br/>+ secret từ fragment, xóa khỏi URL"]
    R2["2 · Kết nối + HELLO + JOIN_ROOM(role=member, invite_id?)"]
    R3["3 · PAKE_MSG (byte mode đầu tiên) ⇄ → KEY_CONFIRM ⇄<br/>hiển thị SAS → chờ PEER_APPROVE"]
    R4["4 · Nhận MANIFEST → người dùng chọn file<br/>kiểm tra navigator.storage.estimate()"]
    R4a["FILE_ACCEPT"]
    R4b["FILE_REJECT(reason)"]
    R5["5 · Nhận KEY_WRAP → unwrap file_key (non-extractable)<br/>tạo file OPFS kích thước size"]
    R6["6 · Vòng nhận, CHUNK_ACK gộp mỗi 16 chunk hoặc 200 ms"]
    R7{"7 · Nhận FILE_DONE<br/>còn thiếu chunk?"}
    R7a["RESUME_REQUEST(missing)"]
    R7b["SHA-256 từ OPFS → FILE_VERIFIED"]
    R8{"8 · Hash khớp?"}
    OK["Cho phép Lưu / Chia sẻ"]
    BAD["Xóa OPFS, báo lỗi"]
    R1 --> R2 --> R3 --> R4
    R4 -->|"chọn"| R4a --> R5 --> R6 --> R7
    R4 -->|"bỏ qua / thiếu chỗ"| R4b
    R7 -->|"còn"| R7a --> R6
    R7 -->|"đủ"| R7b --> R8
    R8 -->|"ok"| OK
    R8 -->|"sai"| BAD
```

```ts
for await (const frame of transport.frames()) {
  const msg = decodeFrame(frame);                              // kiểm tra version, length
  if (msg.type !== MsgType.DATA_CHUNK) { await handleControl(msg); continue; }
  const { fileId, index, sealed } = parseDataChunk(msg.payload);
  const rx = files.get(fileId);
  if (!rx?.fileKey) { pending.push(fileId, frame); continue; } // chunk tới trước KEY_WRAP (≤ 4 MiB)
  if (rx.bitmap.has(index)) continue;                          // trùng (gửi lại) → bỏ qua
  try {
    const plain = await decryptChunk(rx, index, sealed);       // sai tag → throw
    rx.opfs.write(plain, { at: index * rx.chunkSize });
    rx.bitmap.set(index);
    ackBatcher.mark(fileId, index);
  } catch { rx.corrupt.add(index); }                           // sẽ nằm trong RESUME_REQUEST
}
```

* Gửi `RESUME_REQUEST` khi: nhận `FILE_DONE` mà còn thiếu; sau reconnect; hoặc phát hiện mình đang tụt lại (không nhận chunk mới trong 3 s nhưng bitmap còn lỗ).

### 6.5 Thành viên gửi ngược cho host (`send_policy = host_and_members`)

Dùng **cùng engine** gửi / nhận như trên, chỉ đổi vai: thành viên là chủ file, host là đích.

1. Thành viên bấm "Gửi file cho [tên host]" → kiểm tra `limits` → `FILE_ANNOUNCE {targets: [1]}` → chờ `FILE_ANNOUNCE_ACK`.
2. `MANIFEST` (mã hóa bằng `pair_key`) → host thấy "Lan muốn gửi cho bạn: …" → `FILE_ACCEPT` / `FILE_REJECT`.
3. Thành viên `KEY_WRAP(wrap_alg = 0x01)` → relay subscribe host → vòng gửi §6.2 (broadcast tới subscriber duy nhất là host).
4. Host chạy vòng nhận §6.4, gửi `CHUNK_ACK` / `RESUME_REQUEST` / `FILE_VERIFIED` — relay tự chuyển về chủ file.

Trình tự đầy đủ: [02-room-model](02-room-model.md#luồng-phụ--thành-viên-gửi-ngược-cho-host-host_and_members). Thành viên đặt `targets` khác `[1]` → `FILE_ANNOUNCE_ACK(ok = false, POLICY_VIOLATION)`.

### 6.6 Tương lai: `mesh`

Khi bật `send_policy = "mesh"`, luồng gửi giữ nguyên; khác biệt: thành viên chọn `targets` bất kỳ từ `ROSTER`, khóa cặp giữa 2 thành viên là `member_key` và `KEY_WRAP` dùng `wrap_alg = 0x02` ([crypto-spec §8](../security/crypto-spec.md#8-tương-lai-khóa-danh-tính-cho-mesh)).

## 7. Mất kết nối & reconnect

```mermaid
sequenceDiagram
    participant C as Client
    participant R as Relay
    participant H as Host
    Note over C: mất mạng / đổi Wi-Fi ↔ 4G / app xuống nền
    R->>H: PEER_LEFT(reason = disconnected)
    Note over R: giữ chỗ trong disconnect_grace (10 phút)
    loop backoff 0,5 s → 8 s, có thể đổi transport
        C->>R: kết nối lại
    end
    C->>R: HELLO
    C->>R: JOIN_ROOM {room_code, role, session_token}
    R-->>C: ROOM_JOINED {peer_id cũ, session_token mới, limits}
    Note over R: khôi phục subscription
    R->>H: PEER_JOINED(reconnect = true)
    C->>R: RESUME_REQUEST cho mọi file chưa xong
    R->>H: RESUME_REQUEST
```

* Khóa E2EE (`pair_key`, `file_key`) được nạp lại từ IndexedDB — **không chạy lại PAKE**.
* `session_token` mới thay thế token cũ sau mỗi lần reconnect.
* Hết `disconnect_grace` → relay xóa peer; host hết grace → `ROOM_CLOSED(host_left)` cho mọi người nhận.
* Host bấm rời phòng → gửi `CLOSE_ROOM`, thành viên → gửi `LEAVE_ROOM`, rồi đóng kết nối (đang mất mạng thì chờ nối lại tối đa 5 s để gửi; không kịp thì phòng tự đóng khi hết grace). Tải lại trang hoặc `suspend_room` **không** gửi hai bản tin này.

## 8. Xử lý lỗi phía client

| `code` | Có thử lại? | Client làm gì |
| :--- | :--- | :--- |
| `RATE_LIMITED`, `IP_QUOTA_EXCEEDED`, `BUDGET_EXHAUSTED`, `SERVER_BUSY` | Có, sau `retry_after` | Hiển thị thời gian chờ; không tự thử lại liên tục |
| `FILE_TOO_LARGE`, `TOO_MANY_FILES`, `ROOM_QUOTA_EXCEEDED` | Không | Bỏ file khỏi danh sách, giải thích giới hạn |
| `ROOM_FULL`, `ROOM_LOCKED` | Không | Báo người nhận liên hệ host |
| `INVITE_INVALID` | Không | "Lời mời đã được dùng hoặc bị thu hồi" — xin host link mới |
| `POLICY_VIOLATION`, `POLICY_NOT_SUPPORTED` | Không | Ẩn chức năng không được phép theo `send_policy`; nếu vẫn xảy ra là lỗi lập trình |
| `PROTOCOL_VIOLATION` | Không | Lỗi lập trình: ghi log cục bộ, đóng phiên, đề nghị tải lại app |
| `ORIGIN_NOT_ALLOWED` | Không | Lỗi cấu hình triển khai |
| Mất kết nối transport | Có | Reconnect theo §7 |
| Sai `KEY_CONFIRM` | Không (người nhận) | Báo "Mã không đúng", cho nhập lại bằng kết nối mới |
| Hash không khớp | Không | Xóa file, báo lỗi; chủ file có thể gửi lại cả file |

## 9. Ví dụ: gửi 1 ảnh 3 MB cho 2 người nhận

```mermaid
sequenceDiagram
    participant H as Host
    participant R as Relay
    participant L as Lan (peer 2)
    participant M as Minh (peer 3)
    H->>R: POST /api/v1/rooms
    R-->>H: 201 room_code = 4821
    H->>R: HELLO, JOIN_ROOM(host)
    R-->>H: ROOM_JOINED(peer 1)
    L->>R: JOIN_ROOM
    R->>H: PEER_JOINED(2)
    M->>R: JOIN_ROOM
    R->>H: PEER_JOINED(3)
    Note over H,M: PAKE + KEY_CONFIRM với từng người nhận (qua relay)
    H->>R: PEER_APPROVE(2), PEER_APPROVE(3)
    R->>L: PEER_APPROVE
    R->>M: PEER_APPROVE
    H->>R: FILE_ANNOUNCE(f1, 3 MB, 3 chunk)
    R-->>H: FILE_ANNOUNCE_ACK(ok)
    H->>R: MANIFEST(2), MANIFEST(3)
    R->>L: MANIFEST
    R->>M: MANIFEST
    L->>R: FILE_ACCEPT
    R->>H: FILE_ACCEPT(2)
    H->>R: KEY_WRAP(2)
    R->>L: KEY_WRAP (subscribe peer 2)
    H->>R: DATA_CHUNK 0, 1, 2 (peer_id = 0)
    R->>L: DATA_CHUNK 0, 1, 2 (chỉ peer 2)
    M->>R: FILE_ACCEPT
    R->>H: FILE_ACCEPT(3)
    H->>R: KEY_WRAP(3)
    R->>M: KEY_WRAP (subscribe peer 3)
    H->>R: FILE_DONE
    R->>L: FILE_DONE
    R->>M: FILE_DONE
    M->>R: RESUME_REQUEST(missing = 0..3), vào muộn
    R->>H: RESUME_REQUEST(3)
    H->>R: DATA_CHUNK 0, 1, 2 (peer_id = 3)
    R->>M: DATA_CHUNK 0, 1, 2
    L->>R: FILE_VERIFIED(ok)
    R->>H: FILE_VERIFIED(2, ok)
    M->>R: FILE_VERIFIED(ok)
    R->>H: FILE_VERIFIED(3, ok)
```
