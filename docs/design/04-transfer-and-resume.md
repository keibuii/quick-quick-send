# 04 — Truyền file, Fan-out & Resume

> Trạng thái: **Draft v0.1** · Liên quan: [03-wire-protocol](03-wire-protocol.md), [07-limits-and-quota](07-limits-and-quota.md)

## Pipeline phía host

```text
File ──File.slice(1 MiB)──► [Transfer Worker]
                              ├─ SHA-256 streaming (hash-wasm)
                              ├─ AES-256-GCM(file_key, nonce = chunk_index, AAD)
                              └─ frame DATA_CHUNK ──► TransportAdapter ──► relay
```

* `file_id` = 16 byte ngẫu nhiên; `chunk_size` mặc định 1 MiB; `total_chunks = ceil(size / chunk_size)`.
* Đọc chunk kế tiếp chỉ khi transport còn chỗ (backpressure từ `WritableStream` của WT / `bufferedAmount` của WS) → RAM trình duyệt ổn định.
* Chunk gửi lại (bù) dùng lại đúng ciphertext (nonce tất định) — không cần lưu, chỉ cần đọc lại file và mã hóa lại.

## Pipeline phía người nhận

```text
relay ──► TransportAdapter ──► [Transfer Worker]
                                 ├─ giải mã AES-GCM (sai tag → bỏ chunk, đánh dấu thiếu)
                                 ├─ ghi OPFS tại offset chunk_index × chunk_size
                                 └─ cập nhật bitmap (IndexedDB, ghi gộp ~1 s)
FILE_DONE ──► đủ bitmap? ──► SHA-256 đọc tuần tự từ OPFS ──► FILE_VERIFIED
```

## Fan-out tại relay
* Relay giữ `subscriptions: file_id → tập peer_id`. Chỉ peer được host cấp `KEY_WRAP` mới được thêm vào; `CANCEL` / `KICK` / rời phòng sẽ xóa.
* Mỗi `DATA_CHUNK` broadcast (`Bytes`, đếm tham chiếu — không copy dữ liệu) được đẩy vào **hàng đợi gửi của từng subscriber**.

## Backpressure & người nhận chậm
* Mỗi người nhận có hàng đợi riêng giới hạn theo byte (vd **4 MB**).
* Relay **ngừng đọc từ host** khi có subscriber "live" bị đầy hàng đợi, nhưng chỉ chờ tối đa **~2 giây**.
* Quá thời gian đó, subscriber bị đánh dấu **"tụt lại"**: relay **bỏ qua** các chunk broadcast cho người này (không chặn người khác) cho tới khi hàng đợi của họ rút xuống dưới 50%, rồi cho nhận live tiếp.
* Các chunk bị bỏ qua tạo thành "lỗ" trong bitmap của người nhận → được bù theo mục *Bù chunk thiếu* bên dưới. Relay không cần lưu gì thêm và **không ghi đĩa**.
* Nếu **mọi** subscriber đều chậm → relay đơn giản chạy theo tốc độ của họ (backpressure thuần).

## Bù chunk thiếu — một cơ chế cho mọi trường hợp
Người **vào muộn**, người **tụt lại**, người **rớt mạng rồi kết nối lại** đều xử lý giống nhau:
1. Người nhận so bitmap với `total_chunks`, gửi `RESUME_REQUEST` kèm danh sách khoảng còn thiếu (định kỳ hoặc khi nhận `FILE_DONE`).
2. Host gửi lại các chunk đó với `peer_id = X` (gửi riêng), **ưu tiên thấp hơn** luồng broadcast và cũng chịu giới hạn hàng đợi.
3. Khi đủ chunk → người nhận tính SHA-256 từ OPFS → `FILE_VERIFIED`.

## Lưu trạng thái để resume
| Phía | Lưu gì | Ở đâu |
| :--- | :--- | :--- |
| Người nhận | Dữ liệu chunk (ghi theo offset) | OPFS |
| Người nhận | Bitmap chunk, `MANIFEST`, `session_token`, `pair_key`, `file_key` (non-extractable) | IndexedDB |
| Host | Danh sách file, `session_token`, `pair_key[*]`, `file_key[*]`, tiến độ từng người nhận | IndexedDB |
| Relay | Room, peers, `session_token`, subscriptions, bộ đếm quota; giữ thêm **thời gian ân hạn** (vd 10 phút) khi một bên mất kết nối | RAM |

**Reconnect:** client kết nối lại (có thể bằng transport khác) với `JOIN_ROOM` + `session_token` → relay gắn lại `peer_id` cũ và subscription cũ → người nhận gửi `RESUME_REQUEST`.

**Host reload / tab bị hệ điều hành kill:** đối tượng `File` bị mất. App hiển thị "Chọn lại file để tiếp tục" và đối chiếu `name`, `size`, `last_modified`; hash cuối cùng sẽ xác nhận đúng file.

## Hoàn tất & xác minh

1. Host gửi `FILE_DONE` (hash mã hóa bằng `file_key`) sau khi gửi chunk cuối.
2. Người nhận còn thiếu chunk → `RESUME_REQUEST`; đủ → tính SHA-256 từ OPFS.
3. Hash khớp → `FILE_VERIFIED(ok=true)` → cho phép lưu / chia sẻ file. Không khớp → `FILE_VERIFIED(ok=false)`, xóa file trong OPFS, báo lỗi.
4. Host giữ file cho tới khi mọi subscriber đã `FILE_VERIFIED`, rời phòng hoặc phòng đóng.
