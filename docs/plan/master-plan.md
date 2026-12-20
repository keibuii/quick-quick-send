# QuickQuickSend — Kế hoạch & Kiến trúc Hệ thống

> **Lưu ý:** Đây là bản kế hoạch tổng hợp gốc. Từ nay, **nguồn chân lý** là các tài liệu chuyên đề trong [`docs/`](../README.md); khi có khác biệt, tài liệu chuyên đề được ưu tiên.

> **Tagline:** *Gửi ảnh & file nguyên bản tốc độ QUIC.*
> **Mục tiêu:** Xây dựng Progressive Web App (PWA) **QuickQuickSend** cho phép **1 người gửi truyền ảnh, video và file cho nhiều người nhận cùng lúc** (khác mạng LAN / khác nền tảng) mà **giữ nguyên từng byte của file gốc** (dung lượng, định dạng, metadata EXIF), thông qua **Rust Relay Server** dùng **WebTransport (HTTP/3 + QUIC)** làm luồng chính và **WebSocket (TCP)** làm fallback. Dữ liệu được **mã hóa đầu-cuối**: relay không đọc được nội dung và tên file.

---

## 0. Ý tưởng & Phạm vi

**Vấn đề:** Gửi ảnh qua các ứng dụng chat thường bị nén/mất metadata; AirDrop chỉ dùng trong hệ Apple; các công cụ chia sẻ nội bộ thường yêu cầu các máy cùng LAN.

**Giải pháp:** Mở web (hoặc PWA đã cài) → người gửi chọn file → hiện **mã ghép đôi + QR** → nhiều người nhận nhập mã/quét QR để vào phòng → người gửi duyệt từng thiết bị → mỗi người nhận chọn file muốn nhận → file được truyền qua relay, mã hóa E2EE, kiểm tra hash khi kết thúc.

**Trong phạm vi MVP**
* **1 người gửi → N người nhận** trong một phòng (mặc định tối đa 5, xem mục 7). Người gửi upload mỗi chunk **một lần**, relay nhân bản cho những người đã accept.
* Mỗi người nhận **accept / reject từng file**.
* Người nhận vào muộn, mạng chậm hoặc rớt mạng vẫn nhận đủ file (cơ chế bù chunk thiếu).
* Hai thiết bị ở bất kỳ mạng nào (Wi-Fi, 4G/5G, khác NAT).
* Giới hạn dung lượng & quota để bảo vệ relay (mục 7).

**Ngoài phạm vi MVP (hướng mở rộng)**
* Kết nối trực tiếp P2P (WebRTC DataChannel) khi NAT cho phép, relay chỉ làm dự phòng → giảm chi phí băng thông server.
* Nhiều người gửi trong cùng một phòng.
* Tài khoản người dùng & gói quota khác nhau.
* Chạy nhiều instance relay (scale ngang).

---

## 1. Kiến trúc tổng thể

```text
                                                       +---------------------------+
                                                  +--> |  Người nhận A (accept)    |
+-----------------------------+                   |    +---------------------------+
|     Người gửi / Host (PWA)  |                   |    +---------------------------+
| - File.slice() theo chunk   |   upload 1 lần    +--> |  Người nhận B (accept)    |
| - SHA-256 streaming (WASM)  | ----------------+ |    +---------------------------+
| - PAKE với từng người nhận  |                 | |    +---------------------------+
| - file_key + KEY_WRAP       |                 | |    |  Người nhận C (reject)    |
+-----------------------------+                 | |    |  -> không nhận byte nào   |
                                                v |    +---------------------------+
+-----------------------------------------------------------------------------------+
|                     QUICKQUICKSEND RELAY SERVER (Rust / tokio)                    |
|  +---------------------------+  +----------------------+  +--------------------+  |
|  | WebTransport Endpoint     |  | WebSocket Endpoint   |  | REST / Healthcheck |  |
|  | (wtransport, 443/UDP)     |  | (axum, 443/TCP)      |  | tạo room / metrics |  |
|  +-------------+-------------+  +----------+-----------+  +---------+----------+  |
|                +---------------------------+------------------------+             |
|                                            v                                      |
|   Room Registry: DashMap<RoomId, mpsc::Sender<RoomCmd>>  (chỉ tra cứu)            |
|   QuotaManager: hạn mức theo IP (upload / egress / số phòng)                      |
|                                            v                                      |
|   Room Actor (1 tokio task / room)                                                |
|   - Sở hữu toàn bộ state của room: peers, subscriptions, bộ đếm byte              |
|   - Định tuyến frame theo peer_id; fan-out DATA_CHUNK cho người đã subscribe      |
|   - Hàng đợi gửi riêng cho từng người nhận, giới hạn theo BYTE                    |
|   - Kiểm tra giới hạn file / phòng; không ghi đĩa, không giải mã payload          |
+-----------------------------------------------------------------------------------+
```

### Nguyên tắc kiến trúc cốt lõi
1. **Giữ nguyên byte:** File được đọc dưới dạng binary chunk (`Uint8Array`), không nén, không re-encode. Tính toàn vẹn được đảm bảo bởi AES-GCM tag từng chunk + SHA-256 toàn file.
2. **Upload một lần, relay fan-out:** Mỗi chunk chỉ được mã hóa và upload một lần; relay nhân bản cho mọi người nhận đã subscribe file đó. Băng thông upload của người gửi không tăng theo số người nhận.
3. **Người chậm không kéo cả phòng:** Mỗi người nhận có hàng đợi riêng. Người không theo kịp bị "bỏ lại" khỏi luồng live và tự bù chunk thiếu sau (mục 6).
4. **WebTransport mặc định, WebSocket fallback:** Client **thử song song** WT và WS (WT được ưu tiên ~300 ms), dùng kết nối thành công trước và ghi nhớ lựa chọn. Người gửi và người nhận có thể dùng transport khác nhau.
5. **E2EE thật sự (relay không phải bên tin cậy):** Mỗi người nhận có khóa riêng với người gửi (PAKE). Nội dung file mã hóa bằng `file_key` ngẫu nhiên, được bọc riêng cho từng người nhận đã được duyệt.
6. **Relay không có trạng thái file:** Trạng thái resume nằm ở client (OPFS + IndexedDB). Relay chỉ giữ room, danh sách peer, subscription và bộ đếm quota.

---

## 2. Tech Stack đề xuất

### Frontend (PWA — `quickquicksend-web`)
* **Build & UI:** Vite + React / TypeScript.
* **PWA:** `vite-plugin-pwa` (cache app shell, cài lên màn hình chính).
* **Đọc file lớn:** `File.slice()` theo chunk `256 KB – 1 MB`, không nạp toàn bộ file vào RAM.
* **Ghi file lớn:** OPFS (`createSyncAccessHandle` trong Web Worker, ghi theo offset). Kiểm tra dung lượng trống bằng `navigator.storage.estimate()` trước khi accept.
* **Xuất file cho người dùng:**
  * Desktop Chromium: `showSaveFilePicker()` (ghi trực tiếp, không cần OPFS).
  * iOS / Android: lấy `File` từ OPFS → `navigator.share({ files })` (cho phép "Lưu ảnh" vào Photos) hoặc tải về.
* **Hash:** SHA-256 streaming bằng WASM (`hash-wasm`). *Không* dùng `crypto.subtle.digest` cho file lớn vì API này yêu cầu toàn bộ dữ liệu trong RAM.
* **Bảo mật:** PAKE (`spake2` crate biên dịch sang WASM — dùng chung code Rust, hoặc CPace) + Web Crypto API (`HKDF`, `AES-GCM`). `CryptoKey` non-extractable lưu trong IndexedDB để resume sau reload.
* **Trải nghiệm thiết bị:** Screen Wake Lock API khi đang truyền.

### Backend (Rust Relay Server — `quickquicksend-relay`)
* **Async Runtime:** `tokio` (multi-threaded).
* **WebTransport:** `wtransport`.
* **WebSocket & HTTP:** `axum` (WS upgrade, REST tạo room, healthcheck, metrics).
* **State:** mô hình actor (mỗi room 1 task) + `DashMap` chỉ để tra cứu `RoomId → Sender<RoomCmd>`. Không giữ guard của DashMap qua `.await`.
* **Khác:** `serde` / `serde_json`, `bytes`, `tracing`, `governor` (rate limit / token bucket), `rand`, `config` (đọc giới hạn từ TOML/env).

---

## 3. Mô hình Phòng

### 3.1 Vai trò & định danh
* **Host (người gửi):** tạo phòng, duyệt / kick người nhận, gửi file. Mỗi phòng có đúng 1 host.
* **Receiver (người nhận):** vào phòng, chọn file muốn nhận. Tối đa `max_receivers` (mục 7).
* **`peer_id`** (u32) do relay cấp: host = `1`, người nhận = `2, 3, ...` (không tái sử dụng trong cùng phòng). `0` = relay.
* Người nhận **không thấy nhau**; chỉ host thấy danh sách thiết bị.

### 3.2 Luồng chính
```text
Host                         Relay                         Receiver X
 |-- POST /rooms ------------->|  (kiểm tra quota IP)          |
 |<- room_code, limits --------|                               |
 |-- JOIN_ROOM(host) --------->|                               |
 |                             |<---------- JOIN_ROOM(receiver)|
 |<- PEER_JOINED(X) -----------|---- ROOM_JOINED(peer_id=X) -->|
 |<========== PAKE_MSG / KEY_CONFIRM (định tuyến theo peer_id) ===========>|
 |-- PEER_APPROVE(X) --------->|-------------------------------->|
 |-- FILE_ANNOUNCE (rõ) ------>|  (kiểm tra giới hạn, ghi nhận)  |
 |-- MANIFEST (mã hóa riêng X)->|------------------------------->|
 |                             |<-------- FILE_ACCEPT(file_id) --|
 |<- FILE_ACCEPT(X) -----------|                               |
 |-- KEY_WRAP(X, file_id) ---->|-------------------------------->|  relay subscribe X vào file_id
 |== DATA_CHUNK (peer_id=0) ==>|==== fan-out tới mọi subscriber ==>|
 |<- CHUNK_ACK(X) -------------|<--------------------------------|
 |-- FILE_DONE --------------->|-------------------------------->|
 |<- FILE_VERIFIED(X) ---------|<--------------------------------|
```

### 3.3 Quy tắc
* **Bắt đầu truyền:** ngay khi có **người nhận đầu tiên** được cấp `KEY_WRAP` cho file đó. Người accept muộn hơn nhận phần còn lại qua luồng live và **bù phần đầu** bằng `RESUME_REQUEST` (mục 6).
* **Vào muộn:** người nhận được vào phòng bất cứ lúc nào (kể cả khi đang truyền) cho tới khi đủ số lượng hoặc phòng bị khóa.
* **Rời phòng:** người nhận rời không ảnh hưởng ai khác. Host mất kết nối → room giữ trong thời gian ân hạn; hết hạn → đóng phòng, báo cho mọi người nhận.
* **Kick:** host gửi `KICK(peer_id)` → relay ngắt kết nối, hủy mọi subscription của peer đó; host không cấp `file_key` mới cho peer bị kick.
* **Host giữ file:** host cần giữ quyền truy cập file cho tới khi mọi subscriber đã `FILE_VERIFIED`, rời phòng hoặc hết thời gian chờ.

---

## 4. Ghép đôi & Mã hóa đầu-cuối (E2EE)

### 4.1 Mã ghép đôi
Mã hiển thị cho người dùng gồm 2 phần (theo mô hình *magic-wormhole*):

```text
   4821 - 913507
   ^^^^   ^^^^^^
   |      PIN 6 số: CHỈ dùng làm mật khẩu PAKE, KHÔNG BAO GIỜ gửi lên server
   room_code 4 số: server dùng để tìm phòng
```

* **QR code** chứa URL: `https://<host>/r/<room_code>#k=<secret 128-bit base64url>`. Phần `#fragment` không được trình duyệt gửi lên server → secret QR mạnh hơn PIN 6 số.
* Tất cả người nhận dùng **cùng một mã**, nhưng mỗi người chạy PAKE **riêng** với host.
* **Chống đoán PIN:** mỗi lần PAKE thất bại (`KEY_CONFIRM` sai) host đếm 1 lần. Sau **3 lần thất bại** host gửi `LOCK_ROOM` → relay từ chối mọi `JOIN_ROOM` mới; phòng đang truyền vẫn chạy bình thường. Host có thể "Tạo mã mới" để mở lại. (Không hủy phòng khi sai 1 lần để tránh kẻ phá hoại làm hỏng phòng của người khác.)

### 4.2 Thiết lập khóa với từng người nhận
1. Host và người nhận X trao đổi `PAKE_MSG` qua relay (định tuyến bằng `peer_id`).
2. Kết quả PAKE → `HKDF-SHA256` → `pair_key[X]`.
3. Hai bên trao đổi `KEY_CONFIRM` (HMAC trên transcript). Sai → host đếm thất bại, kick X.
4. Host thấy `device_name` của X và bấm **Duyệt** (`PEER_APPROVE`). Chỉ người đã duyệt mới nhận `MANIFEST`.
5. *(Tuỳ chọn)* Hiển thị mã xác nhận ngắn (SAS, ví dụ 4 emoji) suy ra từ `pair_key[X]` để 2 bên so sánh bằng mắt.

### 4.3 Khóa file & bọc khóa
* Với mỗi file, host sinh ngẫu nhiên `file_key` 256-bit. **Mọi chunk của file chỉ được mã hóa một lần** bằng khóa này.
* Khi X accept file, host gửi `KEY_WRAP` = `AES-GCM(pair_key[X], file_key)` với AAD = `file_id || peer_id`.
* `MANIFEST` (tên, MIME, kích thước, `last_modified`, ...) được mã hóa bằng `pair_key[X]` và gửi riêng cho từng người đã duyệt → relay không thấy tên file.
* Peer bị kick vẫn giữ `file_key` của các file **đã** nhận (không tránh được), nhưng không nhận được `file_key` của file mới.

### 4.4 Mã hóa chunk
* Nonce 12 byte: `0x00000000 || u64_be(chunk_index)` — duy nhất trong phạm vi `file_key`. Gửi lại cùng chunk cho người khác hoặc khi resume cho ra cùng ciphertext, không làm lộ thông tin.
* AAD = `version || msg_type || file_id || chunk_index || total_chunks` → chống tráo / phát lại chunk giữa các vị trí hoặc các file.
* Mỗi chunk tăng thêm 16 byte tag.
* **Relay biết:** `file_id`, kích thước và số chunk của file (cần để kiểm tra giới hạn, mục 7), số người nhận. **Relay không biết:** tên file, MIME, nội dung, hash.

---

## 5. Thiết kế Giao thức (Wire Protocol)

Một lớp framing nhị phân dùng chung cho **WebTransport** (luồng byte) và **WebSocket** (mỗi frame = 1 binary message).

### 5.1 Header frame (12 byte, big-endian)
| Trường | Kích thước | Mô tả |
| :--- | :--- | :--- |
| `version` | 1 B | `0x01` |
| `msg_type` | 1 B | loại bản tin (bảng dưới) |
| `flags` | 1 B | bit0 = `ENCRYPTED`; các bit khác dự phòng |
| `reserved` | 1 B | `0x00` |
| `length` | 4 B (u32) | độ dài `payload` tính bằng byte |
| `peer_id` | 4 B (u32) | định tuyến (quy tắc 5.2) |
| `payload` | `length` B | nội dung |

* Trường `length` **bắt buộc** để tách frame trên stream của WebTransport.
* Relay từ chối frame có `length` vượt giới hạn (`chunk_size + 64` B cho `DATA_CHUNK`, `64 KiB` cho bản tin điều khiển) và đóng kết nối.

### 5.2 Quy tắc định tuyến `peer_id`
| Chiều | Ý nghĩa `peer_id` |
| :--- | :--- |
| Host → relay | **Đích đến.** `0` = gửi cho relay (bản tin relay xử lý) hoặc **broadcast tới mọi subscriber** của `file_id` (với `DATA_CHUNK`, `FILE_DONE`); `X` = chỉ gửi cho người nhận X. |
| Receiver → relay | Bỏ qua (client đặt `0`). Relay luôn chuyển cho host, trừ bản tin relay tự xử lý. |
| Relay → client | **Nguồn.** `0` = relay, `1` = host, `X` = người nhận X. |

* Mọi bản tin gắn với một file có **`file_id` 16 B dạng rõ ở đầu payload** để relay định tuyến / kiểm tra mà không cần giải mã.

### 5.3 Danh sách `msg_type`

**Phiên & phòng** (payload JSON dạng rõ)
| Mã | Tên | Chiều | Payload | Mô tả |
| :--- | :--- | :--- | :--- | :--- |
| `0x01` | `HELLO` | client ↔ relay | `protocol_version`, `capabilities` | Bản tin đầu tiên, thỏa thuận phiên bản |
| `0x02` | `JOIN_ROOM` | client → relay | `room_code`, `role`, `device_name`, `session_token?` | Vào phòng; có `session_token` = reconnect |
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
| `0x3F` | `ERROR` | bất kỳ | rõ: `code`, `message`, `file_id?` | Lỗi từ peer hoặc relay (mã lỗi quota ở mục 7) |

> Thông tin accept / reject / tiến độ để dạng rõ vì relay cần để định tuyến và không nhạy cảm. Nội dung, tên file và hash luôn được mã hóa.

### 5.4 Ánh xạ lên Transport
* **WebTransport:**
  * 1 **bidirectional stream** cho mọi bản tin điều khiển (mọi loại trừ `DATA_CHUNK`).
  * 1 hoặc nhiều **unidirectional stream** cho `DATA_CHUNK`. Mỗi frame tự mô tả (`file_id` + `chunk_index`) nên chunk có thể đến **không theo thứ tự**; bên nhận ghi theo offset.
* **WebSocket:** mọi frame là 1 binary message trên một kết nối.
* **Khác transport (WT ↔ WS):** relay tách frame từ phía WT và ghép lại vào 1 kết nối WS (và ngược lại); chỉ cần đọc header 12 byte (+ `file_id` với bản tin file).
* **Chunk đến trước `KEY_WRAP`** (do control stream và data stream độc lập): người nhận giữ tạm tối đa vài MB, phần vượt quá bỏ đi và lấy lại bằng `RESUME_REQUEST`.

---

## 6. Fan-out, Backpressure & Bù chunk thiếu

### 6.1 Fan-out tại relay
* Relay giữ `subscriptions: file_id → tập peer_id`. Chỉ peer được host cấp `KEY_WRAP` mới được thêm vào; `CANCEL` / `KICK` / rời phòng sẽ xóa.
* Mỗi `DATA_CHUNK` broadcast (`Bytes`, đếm tham chiếu — không copy dữ liệu) được đẩy vào **hàng đợi gửi của từng subscriber**.

### 6.2 Backpressure & người nhận chậm
* Mỗi người nhận có hàng đợi riêng giới hạn theo byte (vd **4 MB**).
* Relay **ngừng đọc từ host** khi có subscriber "live" bị đầy hàng đợi, nhưng chỉ chờ tối đa **~2 giây**.
* Quá thời gian đó, subscriber bị đánh dấu **"tụt lại"**: relay **bỏ qua** các chunk broadcast cho người này (không chặn người khác) cho tới khi hàng đợi của họ rút xuống dưới 50%, rồi cho nhận live tiếp.
* Các chunk bị bỏ qua tạo thành "lỗ" trong bitmap của người nhận → được bù ở bước 6.3. Relay không cần lưu gì thêm và **không ghi đĩa**.
* Nếu **mọi** subscriber đều chậm → relay đơn giản chạy theo tốc độ của họ (backpressure thuần).

### 6.3 Bù chunk thiếu — một cơ chế cho mọi trường hợp
Người **vào muộn**, người **tụt lại**, người **rớt mạng rồi kết nối lại** đều xử lý giống nhau:
1. Người nhận so bitmap với `total_chunks`, gửi `RESUME_REQUEST` kèm danh sách khoảng còn thiếu (định kỳ hoặc khi nhận `FILE_DONE`).
2. Host gửi lại các chunk đó với `peer_id = X` (gửi riêng), **ưu tiên thấp hơn** luồng broadcast và cũng chịu giới hạn hàng đợi.
3. Khi đủ chunk → người nhận tính SHA-256 từ OPFS → `FILE_VERIFIED`.

### 6.4 Lưu trạng thái để resume
| Phía | Lưu gì | Ở đâu |
| :--- | :--- | :--- |
| Người nhận | Dữ liệu chunk (ghi theo offset) | OPFS |
| Người nhận | Bitmap chunk, `MANIFEST`, `session_token`, `pair_key`, `file_key` (non-extractable) | IndexedDB |
| Host | Danh sách file, `session_token`, `pair_key[*]`, `file_key[*]`, tiến độ từng người nhận | IndexedDB |
| Relay | Room, peers, `session_token`, subscriptions, bộ đếm quota; giữ thêm **thời gian ân hạn** (vd 10 phút) khi một bên mất kết nối | RAM |

**Reconnect:** client kết nối lại (có thể bằng transport khác) với `JOIN_ROOM` + `session_token` → relay gắn lại `peer_id` cũ và subscription cũ → người nhận gửi `RESUME_REQUEST`.

**Host reload / tab bị hệ điều hành kill:** đối tượng `File` bị mất. App hiển thị "Chọn lại file để tiếp tục" và đối chiếu `name`, `size`, `last_modified`; hash cuối cùng sẽ xác nhận đúng file.

---

## 7. Giới hạn Dung lượng & Quota

Relay không có tài khoản người dùng ở MVP, nên giới hạn được áp theo **file**, **phòng**, **IP** (IPv4 theo từng IP, IPv6 gộp theo `/64`) và **ngân sách băng thông của server**. Mọi giá trị đọc từ `relay.toml` (ghi đè được bằng biến môi trường), đổi mà không cần sửa code.

Giá trị dưới đây được tính cho máy chủ mục tiêu ở mục 8 (**Oracle Cloud A1 — 1 OCPU / 6 GB RAM, egress miễn phí 10 TB/tháng cho cả tài khoản**) và cần chỉnh lại sau benchmark ở Giai đoạn 0.

### 7.1 Cấu hình `relay.toml`

```toml
[runtime]
worker_threads = 1                  # 1 OCPU Arm = 1 core vật lý, thêm thread không có lợi

[frame]
chunk_size_min      = "256KiB"
chunk_size_max      = "1MiB"        # client mặc định dùng 1 MiB để giảm tải CPU
control_frame_max   = "64KiB"

[file]
max_file_size        = "2GiB"       # 2 GB qua 4G mất ~10–18 phút; lớn hơn dễ đứt giữa chừng
max_files_per_room   = 200
max_room_upload      = "5GiB"       # tổng các file đã FILE_ANNOUNCE trong 1 phòng
retransmit_allowance = 0.5          # host được upload tối đa 1,5 × tổng đã announce

[room]
max_receivers         = 5           # fan-out 5 người là mức 1 core xử lý ổn với QUIC
max_room_egress       = "30GiB"     # 5 GiB × 5 người + phần gửi lại
max_room_lifetime     = "3h"
idle_ttl              = "15m"       # chưa có người nhận
disconnect_grace      = "10m"       # mất kết nối được giữ chỗ để resume
max_pake_failures     = 3           # sau đó khóa phòng không nhận người mới

[capacity]
max_connections           = 2000
max_rooms                 = 1000    # mã phòng 4 số cho phép 10 000; giới hạn thấp hơn cho máy nhỏ
max_active_transfer_rooms = 20      # phòng đang truyền dữ liệu; vượt → SERVER_BUSY
per_receiver_queue        = "4MiB"
global_buffer             = "2GiB"  # chừa RAM cho OS, bộ đệm UDP/TCP của kernel và QUIC

[bandwidth]
global_egress        = "400Mbit/s"  # chỉnh sau benchmark (WebSocket có thể cao hơn)
room_egress_max      = "200Mbit/s"  # một phòng không chiếm quá nửa băng thông
# Các phòng đang truyền chia đều global_egress (fair share); phòng nhỏ không bị phòng lớn chèn.

[budget]                             # chống đốt hết 10 TB egress của tài khoản
monthly_egress       = "8TB"        # chừa ~2 TB an toàn cho các dịch vụ khác trong tài khoản
daily_egress         = "400GiB"     # 8 TB / 30 ≈ 270 GB/ngày, cho phép ngày cao điểm ×1,5
soft_threshold       = 0.8          # ≥ 80% → chế độ tiết kiệm
hard_threshold       = 1.0          # 100% → tạm dừng nhận phòng mới
billing_cycle_day    = 1            # ngày reset ngân sách tháng, khớp chu kỳ tính tiền Oracle
timezone             = "Asia/Ho_Chi_Minh"   # ngân sách ngày reset lúc 00:00
persist_interval     = "1m"         # ghi bộ đếm xuống đĩa; restart không làm mất số liệu

[per_ip]
max_open_rooms       = 2
daily_upload         = "10GiB"
daily_egress         = "40GiB"      # cần ~10 người dùng nặng mới hết ngân sách 1 ngày
room_create_rate     = "10/hour"
join_rate            = "30/min"

[transport.quic]
receive_window       = "4MiB"       # trên mỗi kết nối
send_window          = "4MiB"
max_idle_timeout     = "30s"
keep_alive           = "10s"
```

**Các con số này đủ cho mức dùng nào**
* Trường hợp nặng nhất (file 2 GB × 5 người = 10 GB egress): ~**800 lần / tháng** với 8 TB.
* Trường hợp thường gặp (ảnh/video 200 MB × 2 người = 400 MB): ~**20 000 lần / tháng**.
* Một IP mỗi ngày: upload tối đa 10 GB, khiến relay gửi ra tối đa 40 GB.

### 7.2 Chế độ theo ngân sách băng thông

| Chế độ | Điều kiện | Giới hạn cho **phòng mới** |
| :--- | :--- | :--- |
| **Bình thường** | < 80% ngân sách ngày và tháng | như `relay.toml` |
| **Tiết kiệm** | ≥ 80% ngân sách ngày *hoặc* tháng | `max_file_size = 500MiB`, `max_receivers = 3`, `max_room_upload = 1GiB` |
| **Tạm dừng** | ≥ 100% ngân sách ngày *hoặc* tháng | phòng mới nhận `BUDGET_EXHAUSTED` kèm `retry_after`; **phòng đang truyền vẫn được chạy xong** (trong giới hạn `max_room_egress`) |

* Giới hạn đang áp dụng được gửi xuống client trong `limits` của `ROOM_JOINED`, nên UI hiển thị đúng mức hiện hành.
* Bộ đếm ngày/tháng được ghi xuống đĩa mỗi `persist_interval` (file JSON nhỏ hoặc SQLite) và nạp lại khi khởi động.

### 7.3 Kiểm tra ở nhiều lớp
1. **Client (trải nghiệm):** app của host chặn file vượt giới hạn **ngay khi chọn file** và báo rõ lý do ("File tối đa 2 GB"), không đợi upload rồi mới lỗi.
2. **Relay khi nhận `FILE_ANNOUNCE`:** kiểm tra `size ≤ max_file_size`, số file, tổng dung lượng phòng, quota IP, chế độ ngân sách; kiểm tra `total_chunks = ceil(size / chunk_size)` và `chunk_size` nằm trong `[chunk_size_min, chunk_size_max]`. Vượt → `ERROR`, file không được phép gửi.
3. **Relay trong lúc truyền (không tin client):**
   * Chỉ chấp nhận `DATA_CHUNK` có `file_id` đã announce và `chunk_index < total_chunks`; `length ≤ chunk_size + 16 + 20`.
   * Đếm byte upload thực tế của host và byte gửi ra (egress) theo phòng, theo IP, theo ngày/tháng. Vượt hạn mức → `CANCEL` file / đóng phòng kèm `ERROR`.
   * Băng thông gửi ra được điều tiết bằng token bucket (`global_egress`, `room_egress_max`); điều tiết tạo backpressure ngược về host thay vì rớt dữ liệu.
4. **Người nhận:** kiểm tra dung lượng trống (`navigator.storage.estimate()`) trước khi `FILE_ACCEPT`; không đủ → `FILE_REJECT` với lý do `insufficient_storage`.

### 7.4 Mã lỗi
| `code` | Khi nào |
| :--- | :--- |
| `FILE_TOO_LARGE` | File vượt `max_file_size` (của chế độ hiện hành) |
| `TOO_MANY_FILES` | Vượt `max_files_per_room` |
| `ROOM_QUOTA_EXCEEDED` | Vượt tổng upload / egress / thời gian sống của phòng |
| `ROOM_FULL` | Đủ `max_receivers` |
| `ROOM_LOCKED` | Host đã khóa phòng |
| `IP_QUOTA_EXCEEDED` | Vượt hạn mức theo IP (kèm `retry_after`) |
| `RATE_LIMITED` | Tạo phòng / vào phòng quá nhanh |
| `SERVER_BUSY` | Hết `global_buffer`, `max_rooms` hoặc `max_active_transfer_rooms` |
| `BUDGET_EXHAUSTED` | Hết ngân sách egress ngày / tháng (kèm `retry_after`) |
| `PROTOCOL_VIOLATION` | Frame sai định dạng, chunk không hợp lệ |

### 7.5 Triển khai trong code
* **Bộ đếm theo phòng** nằm trong room actor (không cần lock).
* **`QuotaManager`** giữ bộ đếm theo IP (cửa sổ 24 giờ, `DashMap<IpPrefix, Usage>`, dọn định kỳ) và **`BudgetManager`** giữ bộ đếm egress ngày/tháng + chế độ hiện hành (atomic counters, ghi đĩa định kỳ).
* **Token bucket** (`governor`) cho `global_egress` và từng phòng, áp ở hàng đợi gửi của relay.
* Về sau có thể chuyển bộ đếm sang Redis khi chạy nhiều relay, có tài khoản hoặc gói trả phí.

---

## 8. Relay Server — Máy chủ mục tiêu, Hiệu năng & Triển khai

### 8.1 Máy chủ mục tiêu
* **Oracle Cloud Always Free — `VM.Standard.A1.Flex`, 1 OCPU (Arm Ampere, 1 core) / 6 GB RAM**, Ubuntu aarch64.
* **Region Singapore** (RTT từ Việt Nam ~30–50 ms).
* Egress miễn phí **10 TB/tháng cho cả tài khoản** → được quản lý bằng `[budget]` ở mục 7.
* MVP chạy **1 instance** (state trong RAM).

### 8.2 Hiệu năng ước tính (cần xác nhận bằng benchmark)
Mỗi byte file, relay **nhận 1 lần và gửi ra N lần** (N = số người nhận), mỗi lần đều mã hóa/giải mã TLS hoặc QUIC → tải CPU ∝ `kích thước × (1 + N)`.

| Thành phần | Ước tính | Nút thắt? |
| :--- | :--- | :--- |
| Mạng VM | ~1 Gbit/s (shape Flex, cần đo) | Ít khi |
| CPU — WebSocket (TLS/TCP) | ~1 Gbit/s+ tổng vào + ra | Thường không |
| CPU — WebTransport/QUIC (user-space, gói ~1,2 KB) | ~**300–600 Mbit/s** tổng vào + ra | **Có** |
| RAM 6 GB | `global_buffer` 2 GiB → hàng trăm người nhận đồng thời | Không |
| Ngân sách egress 8 TB/tháng | trung bình ~25 Mbit/s liên tục | **Giới hạn dài hạn** |

| Tình huống (VN → Singapore) | Nút thắt | Thời gian ước tính |
| :--- | :--- | :--- |
| 10 ảnh × 5 MB, 1 người nhận, Wi-Fi | Upload người gửi | 5–10 giây |
| 1 GB, 1 người nhận, host Wi-Fi (80–150 Mbit/s) | Upload người gửi | 1–2 phút |
| 1 GB, 1 người nhận, host 4G (15–30 Mbit/s) | Upload người gửi | 5–9 phút |
| 1 GB, 5 người nhận, host Wi-Fi 100 Mbit/s | Relay gửi ra 500 Mbit/s: WS kịp, QUIC chạm trần CPU | WS ~1,5 phút; QUIC ~2–3 phút |
| Kết nối + ghép đôi + bắt đầu truyền | Vài RTT | < 0,5–1 giây |

* Relay chịu ~**5–10 phòng chạy hết tốc độ** cùng lúc (host 4G, 1–2 người nhận); vượt mức đó các phòng **chia băng thông**, không lỗi.
* Trên máy 1 core, **WebTransport có thể chậm hơn WebSocket** do tốn CPU; lợi thế của QUIC nằm ở mạng di động mất gói. Lựa chọn transport ưu tiên được quyết định bằng benchmark Giai đoạn 0.
* Phía trình duyệt (AES-GCM Web Crypto, SHA-256 WASM, OPFS) xử lý hàng trăm MB/s → không phải nút thắt ở tốc độ < 100 Mbit/s.

### 8.3 Tối ưu cho 1 core
* tokio 1 worker; **fan-out không copy** (`Bytes` đếm tham chiếu); client dùng chunk 1 MiB.
* Bật **UDP GSO/GRO** trong `quinn`/`wtransport`; thử BBR cho QUIC.
* *(Tuỳ chọn)* Khi CPU relay > 80%, relay báo client mới **ưu tiên WebSocket** qua `HELLO`.
* sysctl:
  ```bash
  net.core.rmem_max = 16777216
  net.core.wmem_max = 16777216
  net.ipv4.tcp_congestion_control = bbr
  net.core.default_qdisc = fq
  ```

### 8.4 Triển khai
* **Build** cho `aarch64-unknown-linux-gnu` (`rustls`, `quinn`/`wtransport` chạy tốt trên Arm, có tăng tốc AES phần cứng). Đóng gói bằng Docker / script để chuyển máy nhanh khi cần.
* **Mở cổng ở 2 nơi:** `443/TCP` và `443/UDP` trong VCN Security List / NSG **và** trong `iptables` của OS (image Ubuntu của Oracle chặn sẵn). SSH giới hạn theo IP.
* Relay phải **lắng nghe trực tiếp 443/UDP** — nginx và phần lớn CDN/reverse proxy không proxy được WebTransport. Nếu 443/TCP đứng sau proxy, lấy IP thật từ header tin cậy để tính quota.
* **TLS** Let's Encrypt; có cơ chế **nạp lại chứng chỉ** khi gia hạn (hoặc restart có kiểm soát). Môi trường dev: `serverCertificateHashes` (cert ECDSA, hạn ≤ 14 ngày).
* **Tài khoản Oracle:** nâng lên **Pay As You Go** (vẫn miễn phí trong hạn mức) để tránh instance Always Free bị thu hồi khi tải thấp; `[budget]` ngăn phát sinh phí vượt 10 TB.
* Frontend PWA là file tĩnh: phục vụ từ relay hoặc từ hosting tĩnh miễn phí.

### 8.5 Giám sát
* **Metrics:** số phòng / phòng đang truyền, người nhận mỗi phòng, kết nối theo transport (WT/WS), throughput vào/ra, CPU, bộ nhớ hàng đợi, số người "tụt lại", số lần bù chunk, PAKE thất bại, vượt quota theo loại, **egress đã dùng trong ngày/tháng và chế độ ngân sách hiện hành**.
* **Cảnh báo:** CPU > 80% kéo dài, egress tháng đạt 70% / 80% / 100%, relay mất kết nối.

---

## 9. Lưu ý nền tảng (rủi ro với mục tiêu "nguyên bản")

* **iOS – chọn ảnh từ Photos:** iOS có thể tự chuyển HEIC → JPEG hoặc bỏ thông tin vị trí khi chọn qua `<input type="file">`. Cần kiểm chứng sớm; hướng xử lý: để `accept` không giới hạn kiểu ảnh, hướng dẫn chọn qua ứng dụng Files khi cần bản gốc tuyệt đối.
* **Android:** photo picker có thể ẩn GPS trong EXIF. Cần kiểm chứng tương tự.
* **iOS PWA chạy nền:** kết nối bị treo gần như ngay khi chuyển app → bù chunk / resume là bắt buộc; hiển thị cảnh báo "giữ màn hình mở" + Wake Lock. Đặc biệt quan trọng khi **host là iPhone**: host vào nền thì cả phòng dừng.
* **Lưu trên iOS:** không có `showSaveFilePicker`; quota OPFS hạn chế → kiểm tra dung lượng trước khi `FILE_ACCEPT`.
* **`lastModified`** của file không được giữ khi tải về (giới hạn trình duyệt) — nội dung byte và EXIF vẫn nguyên vẹn.
* **Hỗ trợ WebTransport** khác nhau theo trình duyệt/phiên bản → fallback WebSocket luôn phải hoạt động đầy đủ.
* **Host xử lý nhiều người nhận:** host phải chạy PAKE, bọc khóa và theo dõi tiến độ cho tối đa 5 người → giữ logic này trong Web Worker để UI không bị giật.

---

## 10. Lộ trình triển khai (Roadmap) — ước tính 7–11 tuần

### Giai đoạn 0: Đặc tả & Spike (3–5 ngày)
* Chốt wire protocol (mục 5), mô hình phòng (mục 3), thiết kế crypto (mục 4) và giới hạn (mục 7) — **trước khi viết code**, vì các phần này quyết định format frame.
* Spike: `wtransport` chạy được với Chrome/Safari/Firefox; PAKE WASM chạy trên iOS Safari.
* Kiểm chứng hành vi picker ảnh trên iOS/Android (HEIC, EXIF, GPS).
* **Benchmark trên Oracle A1 (1 OCPU / 6 GB):**
  * `iperf3` (TCP & UDP) từ Việt Nam qua Wi-Fi và 4G tới VPS, cả giờ thường và giờ cao điểm (20–23h).
  * Client giả lập bằng Rust: file 1 GB tới 1 / 5 người nhận, lần lượt qua WS và WT; ghi throughput, CPU, RAM.
  * Từ kết quả: chọn transport ưu tiên, chỉnh `global_egress`, `max_receivers`, `max_active_transfer_rooms` trong `relay.toml`.

### Giai đoạn 1: Core Relay (WebSocket) (2–3 tuần)
* Project Rust `quickquicksend-relay`: `tokio` + `axum` WebSocket + REST tạo phòng.
* Framing 12 byte, kiểm tra `length`, định tuyến theo `peer_id`.
* Room actor: peers, duyệt / kick / khóa phòng, `session_token`, TTL & thời gian ân hạn.
* Subscriptions + fan-out `DATA_CHUNK`, hàng đợi theo người nhận, chính sách "tụt lại".
* Giới hạn & quota (mục 7): `relay.toml`, `FILE_ANNOUNCE`, bộ đếm phòng, `QuotaManager` theo IP, `BudgetManager` (ngân sách egress ngày/tháng, chế độ tiết kiệm/tạm dừng, ghi đĩa), token bucket, rate limit.
* Metrics, logging; unit test framing / định tuyến; integration test 1 host + nhiều receiver giả lập (có receiver chậm).

### Giai đoạn 2: PWA + Ghép đôi + E2EE + Truyền file (2–3 tuần)
* UI **Host:** chọn file (chặn file vượt giới hạn), hiện mã + QR, danh sách thiết bị (duyệt / kick / khóa), tiến độ từng người nhận từng file.
* UI **Người nhận:** nhập mã / quét QR, chờ duyệt, danh sách file với lựa chọn accept / reject từng file, lưu file.
* PAKE với nhiều người nhận, `KEY_CONFIRM`, `PEER_APPROVE`, SAS, đếm thất bại + `LOCK_ROOM`.
* `file_key` + `KEY_WRAP`, mã hóa AES-GCM, SHA-256 streaming (WASM).
* Ghi OPFS trong Web Worker, bitmap chunk trong IndexedDB, xuất file (share / tải về / save picker).
* `TransportAdapter` (giai đoạn này chỉ WS, interface sẵn cho WT).

### Giai đoạn 3: WebTransport & Bù chunk / Resume (1–2 tuần)
* Tích hợp `wtransport` vào relay, dùng chung room actor; chuyển đổi WT ↔ WS.
* `TransportAdapter`: thử song song WT/WS, ghi nhớ lựa chọn.
* `RESUME_REQUEST` theo khoảng cho người vào muộn / tụt lại / rớt mạng; gửi lại riêng với ưu tiên thấp.
* Reconnect bằng `session_token`; host chọn lại file khi reload.
* Triển khai lên Oracle A1 (mục 8.4): build aarch64, mở 443/TCP + 443/UDP (Security List + iptables), sysctl, TLS & nạp lại chứng chỉ, giám sát & cảnh báo egress.

### Giai đoạn 4: Hardening & UX Mobile (1–2 tuần)
* Wake Lock, cảnh báo khi chuyển app trên iOS, thông báo lỗi thân thiện cho từng mã lỗi.
* Load test (nhiều phòng × nhiều người nhận), tinh chỉnh hàng đợi, giới hạn và quota.
* Rà soát bảo mật (mục 11).

---

## 11. Checklist kiểm thử trước khi Release

**Toàn vẹn dữ liệu**
* [ ] SHA-256, dung lượng byte và EXIF giống hệt giữa file gốc và file nhận ở **mọi** người nhận (ảnh JPEG/HEIC/RAW, video, file nén).
* [ ] Chunk bị sửa 1 bit trên đường truyền → AES-GCM phát hiện, chunk được yêu cầu gửi lại.

**Phòng nhiều người**
* [ ] 1 host → 5 người nhận: host chỉ upload mỗi chunk một lần (đo băng thông upload của host).
* [ ] Người reject file không nhận được byte nào của file đó.
* [ ] Một người nhận mạng chậm (giới hạn 1 Mbit/s) không làm chậm những người còn lại; người chậm vẫn nhận đủ file.
* [ ] Người vào phòng khi file đã truyền được 70% vẫn nhận đủ file.
* [ ] Kick người nhận giữa chừng → họ ngừng nhận ngay, không nhận được `file_key` của file mới.
* [ ] Người nhận rời phòng không ảnh hưởng người khác; host rời quá thời gian ân hạn → mọi người nhận được `ROOM_CLOSED`.

**Giới hạn & quota**
* [ ] Chọn file vượt `max_file_size` → bị chặn ngay trên UI với thông báo rõ ràng.
* [ ] Egress ngày/tháng đạt 80% → phòng mới tự chuyển sang giới hạn chế độ tiết kiệm; đạt 100% → `BUDGET_EXHAUSTED`, phòng đang truyền vẫn chạy xong.
* [ ] Restart relay → bộ đếm egress ngày/tháng được nạp lại đúng, không reset về 0.
* [ ] Nhiều phòng truyền cùng lúc → tổng egress không vượt `global_egress`, các phòng được chia băng thông công bằng.
* [ ] Client sửa đổi cố tình gửi vượt kích thước đã announce / `chunk_index` sai → relay ngắt với `PROTOCOL_VIOLATION`.
* [ ] Vượt quota phòng / quota IP → `ERROR` đúng mã, kèm `retry_after` khi có.
* [ ] Người nhận thiếu dung lượng → tự động `FILE_REJECT` kèm lý do.

**Transport**
* [ ] Chặn UDP/QUIC → client dùng WebSocket ngay, không phải chờ lâu.
* [ ] Host và người nhận khác transport (WT ↔ WS) truyền thành công.
* [ ] Mạng chậm / mất gói (`tc netem`: 5% loss, 300 ms RTT) vẫn hoàn tất.

**Resume**
* [ ] Ngắt kết nối giữa chừng với file 500 MB – 2 GB, reconnect → chỉ gửi lại phần thiếu.
* [ ] Đổi Wi-Fi ↔ 4G/5G khi đang truyền (cả phía host và người nhận).
* [ ] Người nhận reload trang → tiếp tục từ OPFS/IndexedDB.
* [ ] Host reload → chọn lại file → tiếp tục cho mọi người nhận; chọn sai file → bị phát hiện.

**Bảo mật**
* [ ] Relay (hoặc kẻ tấn công trên đường truyền) không đọc được nội dung, tên file, hash.
* [ ] 3 lần PAKE thất bại → phòng bị khóa, host nhận cảnh báo, phòng đang truyền không bị ảnh hưởng.
* [ ] Người chưa được duyệt không nhận được `MANIFEST` hay `KEY_WRAP`.
* [ ] Dò `room_code` hàng loạt bị rate limit chặn.
* [ ] Phát lại / tráo thứ tự chunk bị phát hiện (AAD).
* [ ] Frame có `length` vượt giới hạn → bị từ chối, không làm relay tốn bộ nhớ.

**Hiệu năng & tài nguyên**
* [ ] Load test 20 phòng đang truyền × 5 người nhận: RAM relay nằm trong `global_buffer`, không rò rỉ khi peer ngắt đột ngột.
* [ ] Bộ nhớ trình duyệt ổn định khi gửi/nhận file 2 GB trên mobile.
* [ ] Hết quota OPFS → báo lỗi rõ ràng trước khi bắt đầu nhận.

**Đa nền tảng & hạ tầng**
* [ ] Test thực tế giữa Android/Chrome, iOS/Safari (trình duyệt và PWA), Windows/macOS (Chrome, Safari, Firefox), kể cả trường hợp host là iPhone.
* [ ] VPS/firewall mở cả `443/TCP` và `443/UDP`; chứng chỉ TLS hoạt động cho cả HTTP/3 và WebSocket; gia hạn chứng chỉ không làm gián đoạn.
