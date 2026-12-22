# 06 — Thiết kế Web Client (PWA, `web/`)

> Trạng thái: **Accepted v1.0** (sau Giai đoạn 0, 2026-12-17) · Liên quan: [03-wire-protocol](03-wire-protocol.md), [04-transfer-and-resume](04-transfer-and-resume.md), [crypto-spec](../security/crypto-spec.md)

## 1. Cấu trúc mã nguồn

```text
web/src/
├── app/                 # entry, chọn màn hình (Lobby ↔ RoomScreen), cấu hình relay
├── features/
│   ├── home/            # trang đầu: Tạo phòng / Quét QR / Nhập mã; quay lại phòng đã lưu
│   ├── join/            # quét QR, nhập mã, xác nhận khi mở link, cảnh báo trình duyệt trong app chat
│   ├── settings/        # tên máy, ngôn ngữ, file đã nhận, giữ màn hình sáng, trợ giúp
│   ├── host/            # phòng của host: bàn tròn 5 chỗ, QR, duyệt, mời riêng, cài đặt phòng
│   ├── member/          # phòng của thành viên: SAS, chờ duyệt, nhận, gửi cho host
│   ├── send/            # chọn file, kiểm tra giới hạn, chọn lại file sau khi tải lại trang
│   ├── receive/         # chọn file muốn nhận, lưu file
│   └── room/            # state phòng dùng chung (`RoomStore`, reducer thuần), tiến độ, cảnh báo, link
├── core/                # KHÔNG phụ thuộc React — test được độc lập
│   ├── protocol/        # codec frame (khớp crates/qqs-protocol + test vectors)
│   ├── transport/       # TransportAdapter: WebSocketConn (mặc định), WebTransportConn (có điều kiện)
│   ├── crypto/          # wrapper SPAKE2 (WASM), HKDF, AES-GCM, KEY_WRAP, SAS
│   ├── transfer/        # chunker, SenderEngine, ReceiverEngine, bitmap, resume
│   ├── session/         # ghép đôi PAKE, phiên trong phòng: nối protocol + crypto + transfer + storage + transport
│   ├── client/          # lệnh / sự kiện main ↔ worker: SessionClient (UI), SessionService (worker)
│   └── storage/         # OPFS (sync access handle), IndexedDB (session, bitmap, khóa)
├── workers/             # transfer.worker.ts: crypto + hash + OPFS chạy ngoài main thread; start.ts khởi động nó
├── ui/                  # component dùng chung, không biết về protocol (nút, icon, vòng tiến độ, bảng trượt)
├── lib/                 # tiện ích (format byte, i18n `t()`, retry, logger)
└── locales/             # chuỗi giao diện theo ngôn ngữ (`vi.ts`, `en.ts`; khóa tiếng Anh)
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

* Chọn transport theo [ADR-0009](../adr/0009-websocket-default-webtransport-opt-in.md): **WS mặc định**, không chạy đua. Hiện WT đang hoãn ([ADR-0011](../adr/0011-defer-webtransport.md)): relay trả `wt_mode = "off"` và không có `endpoints.wt`, nên client chỉ dùng WS. Dùng WT chỉ khi `wt_mode` của relay cho phép (`opt_in` → người dùng đã bật "Mạng yếu: thử QUIC"), trình duyệt có `WebTransport`, **không phải iOS/WebKit**, và thiết bị chưa bị ghi nhớ "WT hỏng".
* WT không kết nối được trong ~3 s → dùng WS cho phiên đó.
* Mất kết nối → reconnect với backoff (0,5 s → 8 s, có jitter; kết nối sống ≥ 10 s thì backoff về lại 0,5 s), gửi `JOIN_ROOM` kèm `session_token`.
* Keepalive: gửi `PING` đều mỗi 15 s, kể cả khi vẫn đang nhận frame (relay đóng kết nối không gửi gì trong `transport.idle_timeout` = 45 s, nên client chỉ nhận cũng phải ping); không nhận được frame nào trong 45 s → tự đóng (mã `4000`) rồi reconnect. Cần thiết vì khi điện thoại đổi Wi-Fi ↔ 4G, socket cũ thường không bao giờ báo `close`.
* `WebTransportConn` giữ uni stream dữ liệu **mở suốt phiên**, chỉ kết thúc bằng `WebTransport.close()`; không bao giờ `writer.close()` stream gửi giữa phiên (lỗi WebKit iOS, xem [03-wire-protocol](03-wire-protocol.md#ánh-xạ-lên-transport)).
* Theo dõi `transport.closed`: khi phiên WT chết, hủy ngay mọi `sendData` / chờ đang treo, reconnect (ưu tiên WS nếu WT vừa chết giữa phiên), rồi resume. Lần đầu WT chết giữa phiên trên một thiết bị → ghi nhớ dùng WS.

## 4. Luồng màn hình

Ứng dụng có ba lối vào: **Tạo phòng**, **Quét QR**, **Nhập mã**; mở link mời thì vào thẳng bước xác nhận. Mockup đã duyệt ngày 2026-12-18 (bàn tròn, màu chính `#00796b`, nền trắng, chưa có chế độ tối).

**Host:** Tạo phòng → bàn tròn 5 chỗ, mã chung `4821-913507` ở giữa, nút **Hiện QR** / **Chép link** → thành viên vào hiện ở một chỗ, thẻ duyệt hiện SAS → **Chọn file** (bỏ file vượt `limits` và nói rõ lý do) → **Gửi** → vòng giữa là phần đã gửi (% và số file), vòng mỗi người là phần người đó đã nhận; **Gửi luôn** để không chờ người chưa trả lời; nút **×** ở mép dưới vòng giữa để hủy từng file hoặc tất cả. Cài đặt phòng: khóa phòng, bật / tắt mã chung, **Mời riêng** (tên → link, tự duyệt mặc định tắt), đóng phòng. Bấm vào một người để xem chi tiết hoặc mời ra. File thành viên gửi tới mở bảng Nhận / Từ chối.

**Thành viên:** Nhập mã / quét QR / mở link → xác nhận tên máy → SAS thật to, chờ host duyệt → danh sách file (tick chọn, hiện dung lượng trống) → tiến độ → Lưu. Nút **Gửi file cho chủ phòng** chỉ hiện khi `send_policy = host_and_members`; đang gửi thì có nút **×** cạnh dòng tiến độ để hủy từng file hoặc tất cả.

* Tiến độ đếm **file**, không đếm ảnh: `24/48`.
* Link được đọc xong thì phần `#secret` bị xóa khỏi thanh địa chỉ.
* Mở link phòng khác khi đang ở một phòng → hỏi ở lại hay rời để vào phòng mới (§2: một phòng tại một thời điểm).
* Trình duyệt trong Zalo / Messenger / Instagram / Line thường không lưu được file → nhắc mở bằng Safari / Chrome, vẫn cho tiếp tục.
* Tải lại trang: trang đầu hiện **Quay lại phòng**. Thành viên nhận tiếp ngay; host phải chọn lại file đang gửi dở (trình duyệt không cho mở lại file), file khác nội dung bị từ chối.
* Lúc mở app, nếu có phòng đã lưu thì hỏi relay `POST /rooms/{code}/seat` (chờ tối đa 3 s). Chỗ không còn → xóa phiên, hiện trang đầu kèm dòng báo: host biết phòng đã đóng vì vắng mặt quá `disconnect_grace` hoặc vì relay khởi động lại (phòng chỉ nằm trong RAM, app không phân biệt được hai trường hợp), thành viên thấy số file đã nhận và nút xem file. Không hỏi được (mất mạng) → vẫn hiện **Quay lại phòng**. Trong lúc chờ trả lời thì hiện "Đang kết nối", không để màn hình trắng.
* Đang trong phòng mà mất mạng: hiện "Mất mạng, đang nối lại"; nối lại xong thì báo "Đã kết nối lại" vài giây.
* Phòng chưa có ai vào: host thấy "Chờ người vào đến HH:MM" (`idle_seconds_left`); hết giờ, hoặc bị từ chối khi quay lại (`PROTOCOL_VIOLATION`), thì màn kết thúc nói rõ lý do và có nút **Tạo phòng mới**. Số phút luôn lấy từ `limits`.
* Thành viên thấy "Chủ phòng", chưa thấy tên host: relay chưa gửi tên host.
* Lưu file: xem bên dưới.

**Lưu file.** "Đã nhận" là file nằm trong OPFS; đưa ra máy cần thêm một bước vì trình duyệt không cho trang web tự ghi vào thư mục tải về hay thư viện ảnh. Một lần bấm mà tải nhiều file thì Brave và Firefox Android chỉ lưu file đầu tiên, nên app **không bao giờ tải nhiều file bằng một lần bấm**. Host và thành viên dùng chung các cách sau:

* **Lưu từng file** (mọi máy): mỗi lần bấm một file; chạm vào dãy ảnh đã nhận cũng mở danh sách này.
* **Tải 1 file .zip** (mọi máy trừ iPhone / iPad): không nén, là một `Blob` trỏ tới các file trong OPFS nên không chép dữ liệu; worker chỉ đọc qua một lượt để tính CRC-32 (`core/storage/zip.ts`, có zip64).
* **Lưu nhiều file qua bảng chia sẻ** (chỉ iPhone / iPad, thay cho .zip): **Lưu N ảnh và video** đưa vào thư viện Ảnh, **Lưu N file khác** đưa vào ứng dụng Tệp, kèm gợi ý chọn "Lưu vào Tệp". Hai loại không đi chung một lần: với danh sách lẫn lộn, mục "Save N Items" của iOS bỏ lại file không phải ảnh / video mà không báo. iOS từ chối nhận nhiều file một lần thì app đưa **Lưu từng file** lên làm nút chính.

Chỉ có một file thì còn một nút **Lưu 1 file** (iPhone / iPad: qua bảng chia sẻ).

* App không biết file đã vào máy hay chưa, nên không ghi "Đã lưu" mà ghi "Đã chuyển sang trình duyệt" / "Đã chuyển N file", và luôn lưu lại được.
* File nào đã chuyển ra máy thì ghi vào IndexedDB (`saved_at` trong `transfers`), nên tắt app rồi mở lại vẫn biết, cả trong phòng lẫn ở màn hình **File đã nhận**.
* Không khóa nút trong lúc chờ: bảng chia sẻ bị hủy có thể không bao giờ trả lời.
* Đã thử rồi bỏ: ghi thẳng vào thư mục người dùng chọn (`showDirectoryPicker`). Chỉ Chrome và Edge có, nên mỗi trình duyệt thành một kiểu.

**Giữ app mở khi truyền.** Điện thoại dừng trang web khi chuyển app hoặc tắt màn hình, host dừng thì cả phòng dừng. Vì vậy:

1. Lần gửi đầu tiên trong phòng: một bảng giải thích, phải bấm **Đã hiểu**.
2. Suốt lúc gửi / nhận: dòng "Đang gửi, đừng chuyển app hay tắt màn hình" luôn hiện. Trên máy tính đổi thành "đừng đóng tab này".
3. Quay lại app: báo vừa tạm dừng và đang chạy tiếp.
4. Chặn thao tác kéo xuống để tải lại trang, vì tải lại làm đứt lượt gửi và phải chọn lại file. Android chỉ cần `overscroll-behavior-y`; Safari bỏ qua thuộc tính này ([WebKit 275947](https://bugs.webkit.org/show_bug.cgi?id=275947)) nên app tự chặn thao tác chạm. Không truyền thì vẫn kéo để tải lại được.
5. Wake Lock giữ màn hình sáng khi đang truyền (tắt được trong cài đặt); xin lại mỗi khi trang hiện trở lại vì trình duyệt tự nhả khi trang bị ẩn.

**Tên máy:** mặc định là loại máy ("iPhone", "Mac") hoặc tên model trên Android, vì trình duyệt không cho đọc tên người dùng đặt. Máy trùng tên trong phòng được đánh số ở phía host ("iPhone 2").

> `features/send` và `features/receive` không gắn cứng với vai trò: `host` và `member` đều dùng cả hai. Thứ tự phụ thuộc: `host`, `member` → `send`, `receive` → `room`.

**Trạng thái lỗi cần thiết kế:** mất mạng (đang kết nối lại), host vắng mặt, phòng bị khóa / đầy / đóng, vượt quota (kèm `retry_after`), thiếu dung lượng, hash không khớp, app bị đưa xuống nền (iOS).

## 5. Lưu trữ

| Dữ liệu | Nơi | Xóa khi |
| :--- | :--- | :--- |
| Chunk đã nhận | OPFS `/{room}/{file_id}.part` | Người dùng xóa / hủy / quá 1 ngày từ lần bấm lưu cuối (chưa lưu: quá 7 ngày), kiểm tra lúc mở app; file nhận dở: phòng đóng hoặc phiên quá 24 h |
| Bitmap, `MANIFEST`, tiến độ | IndexedDB `transfers` | Như trên |
| SHA-256 từng chunk chủ file đã mã hóa ([crypto-spec §5](../security/crypto-spec.md#5-mã-hóa-chunk)) | IndexedDB `chunk_hashes` | Cùng bản ghi `transfers` của file |
| `session_token`, `host_token`, khóa (non-extractable `CryptoKey`) | IndexedDB `sessions` | Phòng đóng / 24 h |
| Transport ưu tiên | localStorage | 24 h |
| Cài đặt (tên máy, ngôn ngữ, giữ màn hình sáng) | localStorage | Không tự xóa |

## 6. PWA & cập nhật

* `vite-plugin-pwa`, chiến lược `prompt` nhưng app tự quyết lúc đổi (`app/use-app-update.ts`), không hỏi người dùng: **không bao giờ cập nhật giữa lúc đang truyền**.
  * Đang ở trang đầu thì tự chuyển sang bản mới rồi tải lại trang. Ở màn hình khác hoặc trong phòng thì đợi đến khi về trang đầu.
  * Mọi tab đổi bản cùng lúc, nên app chờ đến khi không tab nào còn mở phòng, rồi giữ khóa "một phòng trong cả trình duyệt" trong lúc đổi.
  * Trình duyệt chỉ tìm bản mới khi tải trang, nên app tìm thêm mỗi lần người dùng quay lại từ nền.
* CSP nghiêm ngặt, không script bên thứ ba ([security-guidelines](../security/security-guidelines.md)).
* Ngôn ngữ mặc định: tiếng Việt; có tiếng Anh, đổi trong cài đặt.
* Font và thư viện QR (`qr`, phần đọc chỉ tải khi mở camera) đóng gói cùng app, không tải từ bên thứ ba.

## Lưu ý nền tảng (rủi ro với mục tiêu "nguyên bản")

* **Ảnh: hệ điều hành có thể sửa file trước khi trình duyệt đọc** (đã đo, [spike 0.4](../plan/spikes/2026-12-17-pake-and-photos.md)). App chỉ cam kết được *giữ nguyên từng byte của file trình duyệt nhận được* (kiểm bằng SHA-256 đầu-cuối):
  * **iOS, chọn từ Thư viện ảnh:** ảnh HEIC bị **chuyển sang JPEG** (giữ vị trí). **Chọn qua Tệp** thì nhận **HEIC gốc, đủ GPS**.
  * **Android (Chrome và Firefox):** chọn từ thư viện hay Files đều nhận file đã bị **xoá toạ độ GPS** (ghi đè về 0, giữ kích thước) — cơ chế `ACCESS_MEDIA_LOCATION` của Android, web app không xin được quyền này.
  * Hướng xử lý: không đặt `accept` cho input chọn file, trừ Android: ở đó hộp chọn không lọc có thể thiếu bộ sưu tập (Firefox chỉ hiện máy ảnh, máy quay và Files), nên nút chọn file đặt `accept="image/*,video/*"` để mở thẳng bộ chọn ảnh. Đổi lại, trên Android **không chọn được file loại khác** (PDF, zip...), và bộ chọn ảnh có thể thay tên file bằng mã số; UI gợi ý "Muốn gửi ảnh gốc trên iPhone: chọn qua **Tệp**"; nói rõ trong trợ giúp rằng Android có thể bỏ vị trí khỏi ảnh. Video và file khác không bị ảnh hưởng.
* **iOS PWA chạy nền:** kết nối bị treo gần như ngay khi chuyển app → bù chunk / resume là bắt buộc; hiển thị cảnh báo "giữ màn hình mở" + Wake Lock. Đặc biệt quan trọng khi **host là iPhone**: host vào nền thì cả phòng dừng.
* **Lưu trên iOS:** không có `showSaveFilePicker`; quota OPFS hạn chế → kiểm tra dung lượng trước khi `FILE_ACCEPT`.
* **`lastModified`** của file không được giữ khi tải về (giới hạn trình duyệt) — nội dung byte và EXIF vẫn nguyên vẹn.
* **WebTransport** khác nhau theo trình duyệt/phiên bản và có lỗi trên iOS WebKit → WS là đường mặc định, luôn đầy đủ tính năng.
* **Host xử lý nhiều người nhận:** host phải chạy PAKE, bọc khóa và theo dõi tiến độ cho tối đa 5 người → giữ logic này trong Web Worker để UI không bị giật.
