# 06 — Thiết kế Web Client (PWA, `web/`)

> Trạng thái: **Accepted v1.0** (sau Giai đoạn 0, 2026-12-17) · Liên quan: [03-wire-protocol](03-wire-protocol.md), [04-transfer-and-resume](04-transfer-and-resume.md), [crypto-spec](../security/crypto-spec.md)

## 1. Cấu trúc mã nguồn

```text
web/src/
├── app/                 # entry, router, providers, layout, service worker register
├── features/
│   ├── send/            # chọn file, kiểm tra giới hạn, màn hình host (mã, QR, danh sách thiết bị, tiến độ)
│   ├── receive/         # nhập mã / quét QR, chờ duyệt, chọn file, lưu file
│   └── room/            # state phòng dùng chung (peers, files, trạng thái kết nối)
├── core/                # KHÔNG phụ thuộc React — test được độc lập
│   ├── protocol/        # codec frame (khớp crates/qqs-protocol + test vectors)
│   ├── transport/       # TransportAdapter: WebSocketConn (mặc định), WebTransportConn (có điều kiện)
│   ├── crypto/          # wrapper SPAKE2 (WASM), HKDF, AES-GCM, KEY_WRAP, SAS
│   ├── transfer/        # chunker, SenderEngine, ReceiverEngine, bitmap, resume
│   ├── session/         # ghép đôi PAKE, phiên trong phòng: nối protocol + crypto + transfer + storage + transport
│   ├── client/          # lệnh / sự kiện main ↔ worker: SessionClient (UI), SessionService (worker)
│   └── storage/         # OPFS (sync access handle), IndexedDB (session, bitmap, khóa)
├── workers/             # transfer.worker.ts: crypto + hash + OPFS chạy ngoài main thread; start.ts khởi động nó
├── ui/                  # component dùng chung (Button, ProgressBar, QrView, ...)
├── lib/                 # tiện ích (format byte, i18n `t()`, retry, logger)
└── locales/             # chuỗi giao diện theo ngôn ngữ (`vi.ts`; khóa tiếng Anh)
```

**Quy tắc phụ thuộc:** `features → core → lib`; `core` không import `features` / `ui`; `workers` chỉ import `core` + `lib`.

## 2. Mô hình luồng (thread)

| Luồng | Việc |
| :--- | :--- |
| Main thread | React UI, điều khiển phiên, nhận sự kiện tiến độ |
| `transfer.worker` | Đọc `File.slice`, mã hóa / giải mã, SHA-256, ghi OPFS (`createSyncAccessHandle`), giữ kết nối transport |
| Service worker | Cache app shell (PWA), **không** xử lý dữ liệu file |

Main ↔ worker giao tiếp bằng message có kiểu (`core/client/commands.ts`):

* **Lệnh** (main → worker) có `id`, luôn nhận lại đúng một trả lời `Result`; lỗi là giá trị, không ném ngoại lệ. Worker không khởi động được → mọi lệnh trả `UNSUPPORTED`.
* **Sự kiện** (worker → main): `RoomEvent` của `core/session`.
* Nội dung file không đi qua message: main gửi `File`, worker trả `File` trỏ vào OPFS; trình duyệt chỉ chuyển tham chiếu, không copy dữ liệu. Không gửi khóa hay `session_token` ra main thread; chỉ có PIN và secret của link mà host cần hiển thị.
* **Mỗi trình duyệt chỉ ở một phòng tại một thời điểm**, dù là host hay thành viên: một khóa Web Locks chung cho mọi tab, lấy trước khi gọi relay. Cùng tab → `ROOM_OPEN`, tab khác → `ROOM_IN_USE`; muốn vào phòng khác phải rời phòng hiện tại (host rời = đóng phòng). Không có tài khoản nên không chặn được người dùng hai thiết bị hoặc hai trình duyệt.
* Worker dọn dữ liệu hết hạn (§5) lúc khởi động. App phải gọi `suspend_room` trước khi tải lại để cập nhật.
* Sau khi tải lại, host có mã chung **mới** (PIN / secret chỉ nằm trong bộ nhớ) và các lời mời cũ chưa dùng mất hiệu lực; thành viên đã duyệt không phải ghép đôi lại.

## 3. TransportAdapter

```ts
interface Transport {
  readonly kind: 'wt' | 'ws';
  sendControl(frame: Bytes): Promise<void>;       // gửi ngay, không xếp sau dữ liệu
  sendData(frame: Bytes): Promise<void>;          // tôn trọng backpressure
  frames(): AsyncIterable<Bytes>;                 // kết thúc khi kết nối đóng
  readonly lastReceivedAt: number;                // cho keepalive
  readonly closed: Promise<CloseInfo>;
  close(code?: number, reason?: string): void;
}
```

* Chọn transport theo [ADR-0009](../adr/0009-websocket-default-webtransport-opt-in.md): **WS mặc định**, không chạy đua. Dùng WT chỉ khi `wt_mode` của relay cho phép (`opt_in` → người dùng đã bật "Mạng yếu: thử QUIC"), trình duyệt có `WebTransport`, **không phải iOS/WebKit**, và thiết bị chưa bị ghi nhớ "WT hỏng".
* WT không kết nối được trong ~3 s → dùng WS cho phiên đó.
* Mất kết nối → reconnect với backoff (0,5 s → 8 s, có jitter; kết nối sống ≥ 10 s thì backoff về lại 0,5 s), gửi `JOIN_ROOM` kèm `session_token`.
* Keepalive: im lặng ≥ 15 s → gửi `PING`; không nhận được frame nào trong 45 s → tự đóng (mã `4000`) rồi reconnect. Cần thiết vì khi điện thoại đổi Wi-Fi ↔ 4G, socket cũ thường không bao giờ báo `close`.
* `WebTransportConn` giữ uni stream dữ liệu **mở suốt phiên**, chỉ kết thúc bằng `WebTransport.close()`; không bao giờ `writer.close()` stream gửi giữa phiên (lỗi WebKit iOS, xem [03-wire-protocol](03-wire-protocol.md#ánh-xạ-lên-transport)).
* Theo dõi `transport.closed`: khi phiên WT chết, hủy ngay mọi `sendData` / chờ đang treo, reconnect (ưu tiên WS nếu WT vừa chết giữa phiên), rồi resume. Lần đầu WT chết giữa phiên trên một thiết bị → ghi nhớ dùng WS.

## 4. Luồng màn hình

**Host:** Chọn file → (chặn file vượt `limits`) → Màn hình phòng: mã chung `4821-913507` + QR + nút sao chép link; nút **"Thêm người nhận"** (nhập tên → link / QR riêng, bật / tắt tự duyệt; tùy chọn tắt mã chung) → Danh sách thiết bị (tên lời mời hoặc tên tự khai ⚠️, SAS, Duyệt / Kick / Khóa phòng) → Tiến độ theo từng thành viên × từng file → **File gửi tới bạn** (Nhận / Từ chối, tiến độ) → Hoàn tất.

**Thành viên:** Nhập mã / mở link → Kết nối & ghép đôi (hiển thị SAS thật to) → Chờ host duyệt → Danh sách file (tick chọn, hiện dung lượng trống) → Tiến độ → Lưu (save picker / share / tải về). Nút **"Gửi file cho [tên host]"** (chỉ hiện khi `send_policy = host_and_members`) dùng cùng luồng chọn file và tiến độ như host.

> `features/send` và `features/receive` không gắn cứng với vai trò: host và thành viên đều dùng cả hai (SenderEngine / ReceiverEngine trong `core/transfer`). Vai trò chỉ quyết định UI quản lý phòng.

**Trạng thái lỗi cần thiết kế:** mất mạng (đang kết nối lại), host vắng mặt, phòng bị khóa / đầy / đóng, vượt quota (kèm `retry_after`), thiếu dung lượng, hash không khớp, app bị đưa xuống nền (iOS).

## 5. Lưu trữ

| Dữ liệu | Nơi | Xóa khi |
| :--- | :--- | :--- |
| Chunk đã nhận | OPFS `/{room}/{file_id}.part` | Sau khi lưu thành công / hủy / quá 7 ngày |
| Bitmap, `MANIFEST`, tiến độ | IndexedDB `transfers` | Như trên |
| `session_token`, `host_token`, khóa (non-extractable `CryptoKey`) | IndexedDB `sessions` | Phòng đóng / 24 h |
| Transport ưu tiên | localStorage | 24 h |

## 6. PWA & cập nhật

* `vite-plugin-pwa`, chiến lược `prompt` khi có bản mới: **không tự cập nhật giữa lúc đang truyền**.
* CSP nghiêm ngặt, không script bên thứ ba ([security-guidelines](../security/security-guidelines.md)).
* Ngôn ngữ mặc định: tiếng Việt; chuỗi UI đặt trong file i18n để thêm tiếng Anh sau.

## Lưu ý nền tảng (rủi ro với mục tiêu "nguyên bản")

* **Ảnh: hệ điều hành có thể sửa file trước khi trình duyệt đọc** (đã đo, [spike 0.4](../plan/spikes/2026-12-17-pake-and-photos.md)). App chỉ cam kết được *giữ nguyên từng byte của file trình duyệt nhận được* (kiểm bằng SHA-256 đầu-cuối):
  * **iOS, chọn từ Thư viện ảnh:** ảnh HEIC bị **chuyển sang JPEG** (giữ vị trí). **Chọn qua Tệp** thì nhận **HEIC gốc, đủ GPS**.
  * **Android (Chrome và Firefox):** chọn từ thư viện hay Files đều nhận file đã bị **xoá toạ độ GPS** (ghi đè về 0, giữ kích thước) — cơ chế `ACCESS_MEDIA_LOCATION` của Android, web app không xin được quyền này.
  * Hướng xử lý: không đặt `accept` cho input chọn file; UI gợi ý "Muốn gửi ảnh gốc trên iPhone: chọn qua **Tệp**"; nói rõ trong trợ giúp rằng Android có thể bỏ vị trí khỏi ảnh. Video và file khác không bị ảnh hưởng.
* **iOS PWA chạy nền:** kết nối bị treo gần như ngay khi chuyển app → bù chunk / resume là bắt buộc; hiển thị cảnh báo "giữ màn hình mở" + Wake Lock. Đặc biệt quan trọng khi **host là iPhone**: host vào nền thì cả phòng dừng.
* **Lưu trên iOS:** không có `showSaveFilePicker`; quota OPFS hạn chế → kiểm tra dung lượng trước khi `FILE_ACCEPT`.
* **`lastModified`** của file không được giữ khi tải về (giới hạn trình duyệt) — nội dung byte và EXIF vẫn nguyên vẹn.
* **WebTransport** khác nhau theo trình duyệt/phiên bản và có lỗi trên iOS WebKit → WS là đường mặc định, luôn đầy đủ tính năng.
* **Host xử lý nhiều người nhận:** host phải chạy PAKE, bọc khóa và theo dõi tiến độ cho tối đa 5 người → giữ logic này trong Web Worker để UI không bị giật.
