# 09 — API & Cách gửi dữ liệu

> Trạng thái: **Draft v0.1** · Liên quan: [03-wire-protocol](03-wire-protocol.md), [04-transfer-and-resume](04-transfer-and-resume.md), [crypto-spec](../security/crypto-spec.md), [07-limits-and-quota](07-limits-and-quota.md)
>
> Tài liệu này là **hướng dẫn tích hợp**: client gọi API nào, mở kết nối ra sao, gửi / nhận từng bản tin theo thứ tự nào. Định nghĩa gốc của header và danh sách `msg_type` nằm ở [03-wire-protocol](03-wire-protocol.md).

## 1. Tổng quan bề mặt API

| Loại | Endpoint | Dùng cho |
| :--- | :--- | :--- |
| REST | `GET  /api/v1/limits` | Giới hạn & chế độ ngân sách hiện hành (UI kiểm tra file trước khi tạo phòng) |
| REST | `POST /api/v1/rooms` | Host tạo phòng, nhận `room_code`, `host_token` |
| WebTransport | `https://relay.<domain>/v1/wt` | Kết nối thời gian thực (ưu tiên) |
| WebSocket | `wss://relay.<domain>/v1/ws` (subprotocol `qqs.v1`) | Kết nối thời gian thực (fallback) |
| Vận hành | `GET /healthz`, `GET /metrics` | Healthcheck công khai; metrics chỉ cho mạng nội bộ / token |

* Mọi endpoint chỉ qua HTTPS / HTTP/3. Relay kiểm tra header `Origin` của REST, WS và WT với `server.allowed_origins`.
* **Không có** API tra cứu phòng theo mã (`GET /rooms/{code}`) để tránh dò phòng; người nhận vào phòng trực tiếp bằng `JOIN_ROOM`.

## 2. REST API

### Định dạng lỗi chung

```json
{ "code": "RATE_LIMITED", "message": "Too many rooms created", "retry_after": 120 }
```

| HTTP | `code` | Ghi chú |
| :--- | :--- | :--- |
| 400 | `PROTOCOL_VIOLATION` | Body sai schema |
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
  "protocol_versions": [1]
}
```

`mode`: `normal` | `saver` | `paused`. Cache phía client tối đa 60 s.

### `POST /api/v1/rooms`

Request:
```json
{ "device_name": "MacBook của Huy" }
```

Response `201 Created`:
```json
{
  "room_code": "4821",
  "host_token": "b64url-32-bytes",
  "expires_at": "2026-12-17T10:15:00Z",
  "endpoints": {
    "wt": "https://relay.example.com/v1/wt",
    "ws": "wss://relay.example.com/v1/ws"
  },
  "limits": { "mode": "normal", "max_file_size": 2147483648, "max_receivers": 5, "chunk_size": 1048576 }
}
```

* `host_token` (256-bit ngẫu nhiên) **bắt buộc** trong `JOIN_ROOM` với `role = "host"`; chỉ người tạo phòng có token này → không ai khác chiếm vai trò host được bằng `room_code`.
* `expires_at` = thời điểm hết `idle_ttl` nếu host chưa kết nối realtime.
* PIN 6 số và secret QR **do client host tự sinh**, không có trong request / response.

## 3. Kết nối realtime

### 3.1 Mở kết nối

```text
Client                                  Relay
  |--- WT CONNECT /v1/wt  (hoặc WS upgrade /v1/ws, subprotocol qqs.v1) --->|
  |--- [WT] mở 1 bidirectional stream = control stream ------------------->|
  |--- HELLO {protocol_version, capabilities, client} -------------------->|
  |<-- HELLO {protocol_version, capabilities, server} ---------------------|
  |--- JOIN_ROOM {...} --------------------------------------------------->|
  |<-- ROOM_JOINED {peer_id, session_token, limits}  hoặc  ERROR ----------|
```

* `HELLO` phải là bản tin đầu tiên, trong 5 s sau khi kết nối; nếu không relay đóng kết nối.
* Client chạy TransportAdapter: thử WT, sau ~300 ms chưa xong thì mở thêm WS, dùng cái thành công trước ([06-web-client](06-web-client.md#3-transportadapter)).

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
type JoinRoom     = { room_code: string; role: 'host' | 'receiver'; device_name: string;
                      host_token?: string;      // bắt buộc khi role = 'host'
                      session_token?: string }; // có = reconnect
type RoomJoined   = { peer_id: number; session_token: string; limits: Limits };
type PeerJoined   = { peer_id: number; device_name: string; reconnect: boolean };
type PeerLeft     = { peer_id: number; reason: 'left' | 'disconnected' | 'kicked'; grace_seconds: number };
type PeerApprove  = { approved: boolean };             // header.peer_id = người nhận đích
type Kick         = { peer_id: number; reason?: string };
type LockRoom     = { locked: boolean };
type RoomClosed   = { reason: 'host_left' | 'expired' | 'quota' | 'closed_by_host' };
type Ping         = { ts: number };

// Truyền file
type FileAnnounce    = { file_id: string; size: number; chunk_size: number; total_chunks: number };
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

### 5.2 Bản tin nhị phân (cờ `ENCRYPTED` = 1 trừ `PAKE_MSG`, `KEY_CONFIRM`)

| Bản tin | Layout payload |
| :--- | :--- |
| `PAKE_MSG` | `mode (1: 0x01 = PIN, 0x02 = QR) ‖ spake2_message` (mode chỉ ở bản tin đầu của người nhận; bản tin của host bỏ byte mode) |
| `KEY_CONFIRM` | `mac (32)` |
| `MANIFEST` | `nonce (12) ‖ ciphertext ‖ tag (16)` — khóa `pair_key[X]` |
| `KEY_WRAP` | `file_id (16) ‖ nonce (12) ‖ wrapped_file_key (32) ‖ tag (16)` |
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

```text
1. GET /api/v1/limits           → kiểm tra file đã chọn (size, số lượng); chặn ngay nếu vượt
2. POST /api/v1/rooms           → room_code, host_token; client sinh PIN + secret QR, hiển thị mã & QR
3. Kết nối + HELLO + JOIN_ROOM(role=host, host_token)
4. Với mỗi PEER_JOINED(X):
     PAKE_MSG ⇄ (2 lượt) → KEY_CONFIRM ⇄ → hiển thị device_name + SAS → người dùng bấm Duyệt
     → PEER_APPROVE(peer_id=X)
5. Với mỗi file: sinh file_id, file_key → FILE_ANNOUNCE → chờ FILE_ANNOUNCE_ACK(ok)
6. Gửi MANIFEST (mã hóa bằng pair_key[X]) cho từng người đã duyệt (kể cả người duyệt muộn)
7. Với mỗi FILE_ACCEPT(X, file_id): KEY_WRAP(peer_id=X) → bắt đầu / tiếp tục vòng gửi của file
8. Vòng gửi (§6.2); song song xử lý CHUNK_ACK (tiến độ), RESUME_REQUEST (gửi lại), FILE_VERIFIED
9. Hết chunk → FILE_DONE(peer_id=0) → giữ file tới khi mọi subscriber FILE_VERIFIED / rời / phòng đóng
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
* **Người accept muộn:** chỉ cần `KEY_WRAP` rồi để họ tự `RESUME_REQUEST` phần đầu.
* **Hủy:** `CANCEL {file_id}` → dừng vòng gửi, relay hủy subscription của file.

### 6.3 Backpressure phía client

| Transport | Cách chờ trong `sendData` |
| :--- | :--- |
| WebTransport | `await writer.ready` rồi `writer.write(frame)`; luân phiên giữa 1–4 uni stream |
| WebSocket | Trước khi gửi, chờ tới khi `ws.bufferedAmount < 4 MiB` (poll 10–20 ms); sau đó `ws.send(frame)` |

Chỉ đọc chunk tiếp theo sau khi `sendData` trả về → bộ nhớ trình duyệt giữ ở mức vài MB bất kể kích thước file. Khi relay điều tiết băng thông (token bucket), áp lực truyền ngược về đây một cách tự nhiên.

### 6.4 Phía người nhận

```text
1. Mở link QR (hoặc nhập mã) → lấy room_code (+ secret QR từ #fragment, xóa khỏi URL)
2. Kết nối + HELLO + JOIN_ROOM(role=receiver)
3. PAKE_MSG (byte mode đầu tiên) ⇄ → KEY_CONFIRM ⇄ → hiển thị SAS → chờ PEER_APPROVE
4. Nhận MANIFEST → người dùng chọn file; kiểm tra navigator.storage.estimate()
     → FILE_ACCEPT hoặc FILE_REJECT(reason) cho từng file
5. Nhận KEY_WRAP → unwrap file_key (non-extractable) → tạo file OPFS kích thước size
6. Vòng nhận (dưới đây); CHUNK_ACK gộp mỗi 16 chunk hoặc 200 ms
7. Nhận FILE_DONE → còn thiếu? RESUME_REQUEST(missing) : SHA-256 từ OPFS → FILE_VERIFIED
8. ok → cho phép Lưu / Chia sẻ; sai → xóa OPFS, báo lỗi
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

## 7. Mất kết nối & reconnect

```text
Client                                             Relay
  |  (mất mạng / đổi Wi-Fi ↔ 4G / app xuống nền)        |  giữ chỗ disconnect_grace (10 phút),
  |                                                   |  báo PEER_LEFT(reason=disconnected) cho host
  |--- kết nối lại (backoff 0,5 s → 8 s, có thể đổi transport) ->|
  |--- HELLO → JOIN_ROOM {room_code, role, session_token} ------->|
  |<-- ROOM_JOINED {peer_id cũ, session_token mới, limits} -------|  khôi phục subscription
  |--- (người nhận) RESUME_REQUEST cho mọi file chưa xong ------->|
```

* Khóa E2EE (`pair_key`, `file_key`) được nạp lại từ IndexedDB — **không chạy lại PAKE**.
* `session_token` mới thay thế token cũ sau mỗi lần reconnect.
* Hết `disconnect_grace` → relay xóa peer; host hết grace → `ROOM_CLOSED` cho mọi người nhận.

## 8. Xử lý lỗi phía client

| `code` | Có thử lại? | Client làm gì |
| :--- | :--- | :--- |
| `RATE_LIMITED`, `IP_QUOTA_EXCEEDED`, `BUDGET_EXHAUSTED`, `SERVER_BUSY` | Có, sau `retry_after` | Hiển thị thời gian chờ; không tự thử lại liên tục |
| `FILE_TOO_LARGE`, `TOO_MANY_FILES`, `ROOM_QUOTA_EXCEEDED` | Không | Bỏ file khỏi danh sách, giải thích giới hạn |
| `ROOM_FULL`, `ROOM_LOCKED` | Không | Báo người nhận liên hệ host |
| `PROTOCOL_VIOLATION` | Không | Lỗi lập trình: ghi log cục bộ, đóng phiên, đề nghị tải lại app |
| `ORIGIN_NOT_ALLOWED` | Không | Lỗi cấu hình triển khai |
| Mất kết nối transport | Có | Reconnect theo §7 |
| Sai `KEY_CONFIRM` | Không (người nhận) | Báo "Mã không đúng", cho nhập lại bằng kết nối mới |
| Hash không khớp | Không | Xóa file, báo lỗi; host có thể gửi lại cả file |

## 9. Ví dụ: gửi 1 ảnh 3 MB cho 2 người nhận

```text
Host                                Relay                       Lan (peer 2)        Minh (peer 3)
 | POST /api/v1/rooms ------------->| 201 room_code=4821          |                   |
 | HELLO, JOIN_ROOM(host) --------->| ROOM_JOINED(peer 1)         |                   |
 |                                  |<-- JOIN_ROOM --------------|                   |
 |<- PEER_JOINED(2) ----------------|<------------------------------------ JOIN_ROOM-|
 |<- PEER_JOINED(3) ----------------|                             |                   |
 |<=== PAKE / KEY_CONFIRM ===========================>(2)          (3)<==============>|
 | PEER_APPROVE(2), PEER_APPROVE(3)->|---------------------------->|------------------>|
 | FILE_ANNOUNCE(f1, 3 MB, 3 chunk)->|                             |                   |
 |<- FILE_ANNOUNCE_ACK(ok) ---------|                             |                   |
 | MANIFEST(2), MANIFEST(3) ------->|---------------------------->|------------------>|
 |<- FILE_ACCEPT(2) ----------------|<----------------------------|                   |
 | KEY_WRAP(2) -------------------->|----------------------------> (subscribe 2)       |
 | DATA_CHUNK 0,1,2 (peer 0) ------>|----------------------------> (chỉ peer 2)        |
 |<- FILE_ACCEPT(3) ----------------|<------------------------------------------------|
 | KEY_WRAP(3) -------------------->|------------------------------------------------> (subscribe 3)
 | FILE_DONE ---------------------->|---------------------------->|------------------>|
 |                                  |<-- RESUME_REQUEST([0,3]) -----------------------| (vào muộn)
 | DATA_CHUNK 0,1,2 (peer 3) ------>|------------------------------------------------>|
 |<- FILE_VERIFIED(2, ok) ----------|<----------------------------|                   |
 |<- FILE_VERIFIED(3, ok) ----------|<------------------------------------------------|
```
