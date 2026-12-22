# 04 — Truyền file, Fan-out & Resume

> Trạng thái: **Accepted v1.0** (sau Giai đoạn 0, 2026-12-17) · Liên quan: [03-wire-protocol](03-wire-protocol.md), [07-limits-and-quota](07-limits-and-quota.md)

## Pipeline phía chủ file

> Chủ file là host khi gửi cho thành viên, hoặc thành viên khi gửi ngược cho host (`send_policy = host_and_members`). Pipeline giống nhau.

```mermaid
flowchart LR
    F["File"] -->|"File.slice(1 MiB)"| S
    subgraph W["Transfer Worker"]
        direction TB
        S["SHA-256 streaming (hash-wasm)"]
        E["AES-256-GCM<br/>(file_key, nonce = chunk_index, AAD)"]
        FR["frame DATA_CHUNK"]
        S --> E --> FR
    end
    FR --> T["TransportAdapter"] --> R["Relay"]
```

* `file_id` = 16 byte ngẫu nhiên; `chunk_size` mặc định 1 MiB; `total_chunks = ceil(size / chunk_size)`.
* Đọc chunk kế tiếp chỉ khi transport còn chỗ (backpressure từ `WritableStream` của WT / `bufferedAmount` của WS) → RAM trình duyệt ổn định.
* Chunk gửi lại (bù) dùng lại đúng ciphertext (nonce tất định) — không cần lưu, chỉ cần đọc lại file và mã hóa lại.

## Pipeline phía người nhận

```mermaid
flowchart TD
    R["Relay"] --> T["TransportAdapter"]
    subgraph W["Transfer Worker"]
        D{"Giải mã AES-GCM"}
        X["Bỏ chunk, đánh dấu thiếu"]
        O["Ghi OPFS tại offset<br/>chunk_index × chunk_size"]
        B["Cập nhật bitmap<br/>(IndexedDB, ghi gộp ~1 s)"]
        D -->|"sai tag"| X
        D -->|"ok"| O --> B
    end
    T --> D
    FD["FILE_DONE"] --> Q{"Đủ bitmap?"}
    Q -->|"chưa"| RR["RESUME_REQUEST"]
    Q -->|"đủ"| H["SHA-256 đọc tuần tự từ OPFS"] --> V["FILE_VERIFIED"]
```

## Fan-out tại relay
* Relay giữ `subscriptions: file_id → tập peer_id`. Chỉ đích được **chủ file** cấp `KEY_WRAP` mới được thêm vào; `CANCEL` / `KICK` / rời phòng sẽ xóa. Khi chủ file hủy file, hoặc relay dừng file vì quota, file đó đóng hẳn: relay không nhận thêm `KEY_WRAP` hay `DATA_CHUNK` của nó nữa.
* Mỗi `DATA_CHUNK` broadcast (`Bytes`, đếm tham chiếu — không copy dữ liệu) được đẩy vào **hàng đợi gửi của từng subscriber**.

## Backpressure & người nhận chậm
* Mỗi người nhận có hàng đợi riêng giới hạn theo byte (vd **4 MB**).
* Relay **ngừng đọc từ chủ file** khi có subscriber "live" bị đầy hàng đợi, nhưng mỗi subscriber chỉ được **giữ chân chủ file tổng cộng ~2 giây** (`lag_timeout`). Relay cộng dồn thời gian chờ vào "nợ giữ chân" của subscriber đó; nợ giảm dần 10% theo thời gian thực. Tính *tổng* chứ không tính *mỗi lần chờ*: người nhận chậm nhưng vẫn rút dữ liệu đều đặn thì lần chờ nào cũng ngắn, nhưng vẫn kéo cả phòng xuống tốc độ của họ (phát hiện khi benchmark, xem [kết quả](../plan/benchmarks/2026-12-17-docker-mac.md)).
* Hết hạn mức đó, subscriber bị đánh dấu **"tụt lại"**: relay **bỏ qua** các chunk broadcast cho người này (không chặn người khác) cho tới khi hàng đợi của họ rút xuống dưới 50%, rồi cho nhận live tiếp.
* Các chunk bị bỏ qua tạo thành "lỗ" trong bitmap của người nhận → được bù theo mục *Bù chunk thiếu* bên dưới. Relay không cần lưu gì thêm và **không ghi đĩa**.
* Nếu **mọi** subscriber đều chậm → relay đơn giản chạy theo tốc độ của họ (backpressure thuần).
* Chunk gửi riêng cho một người (`peer_id = X`, tức chunk bù) **không bao giờ bị bỏ qua**, kể cả khi X đang bị đánh dấu tụt lại: không ai khác chờ chunk đó, nên relay chờ hàng đợi của X (backpressure lên chủ file). Nếu bỏ qua, người chậm sẽ không bao giờ nhận đủ file.

## Bù chunk thiếu — một cơ chế cho mọi trường hợp
Người **vào muộn**, người **tụt lại**, người **rớt mạng rồi kết nối lại** đều xử lý giống nhau:
1. Người nhận so bitmap với `total_chunks`, gửi `RESUME_REQUEST` kèm danh sách khoảng còn thiếu (định kỳ, sau khi kết nối lại, hoặc sau `FILE_DONE`). Sau `FILE_DONE` nên **chờ luồng dữ liệu yên** (vd 500 ms không có chunk) rồi mới hỏi: `FILE_DONE` đi trên luồng điều khiển nên có thể tới trước vài chunk cuối, hỏi ngay sẽ làm chủ file gửi trùng.
   * Trước `FILE_DONE`, khi không nhận được chunk nào trong ~3 s (tụt lại / mất chunk), người nhận chỉ hỏi các lỗ **phía sau chunk mới nhất đã thấy**: phần phía trước vẫn đang tới theo luồng live, hỏi sớm sẽ thành gửi trùng.
   * Đã đủ chunk mà chưa có `FILE_DONE` (bị mất) → gửi `RESUME_REQUEST` với `missing` rỗng; chủ file hiểu là "gửi lại `FILE_DONE` cho tôi".
   * Vừa kết nối lại mà chưa có `FILE_DONE`: cũng chỉ hỏi các lỗ phía sau chunk mới nhất (có thể rỗng), vì phần phía trước vẫn đang tới theo luồng live. Nếu luồng live đã xong trong lúc rớt mạng, chủ file trả lời bằng `FILE_DONE` và người nhận hỏi nốt phần còn lại.
   * Đồng ý nhận sau khi luồng live đã xong: chủ file gửi `FILE_DONE` ngay sau `KEY_WRAP`, người nhận hỏi toàn bộ chunk.
   * Chunk giải mã sai tag hoặc sai độ dài bị bỏ, vẫn tính là thiếu.
2. Chủ file gửi lại các chunk đó với `peer_id = X` (gửi riêng), **ưu tiên thấp hơn** luồng broadcast và cũng chịu giới hạn hàng đợi; xong thì gửi lại `FILE_DONE` cho riêng X (người rớt mạng lúc cuối chưa nhận được). Chunk gửi bù tính vào `retransmit_allowance` ([07](07-limits-and-quota.md#kiểm-tra-ở-nhiều-lớp)).
3. Khi đủ chunk → người nhận tính SHA-256 từ OPFS → `FILE_VERIFIED`.

## Lưu trạng thái để resume
| Phía | Lưu gì | Ở đâu |
| :--- | :--- | :--- |
| Người nhận | Dữ liệu chunk (ghi theo offset) | OPFS |
| Người nhận | Bitmap chunk (ghi sau khi flush OPFS), `MANIFEST`, `session_token`, `pair_key`, `file_key` (non-extractable) | IndexedDB |
| Chủ file | Danh sách file đang gửi, số chunk đã phát live, `session_token`, `host_token` (host), `pair_key[*]`, `file_key[*]` (bản bọc), tiến độ từng đích | IndexedDB |
| Relay | Room, peers, `session_token`, subscriptions, bộ đếm quota; giữ thêm **thời gian ân hạn** (vd 10 phút) khi một bên mất kết nối | RAM |

**Reconnect:** client kết nối lại (có thể bằng transport khác) với `JOIN_ROOM` + `session_token` → relay gắn lại `peer_id` cũ và subscription cũ → người nhận gửi `RESUME_REQUEST`.

**Bản tin mất theo kết nối cũ** được gửi lại khi vào lại phòng; bên nhận bỏ qua nếu đã có:
* Chủ file: `MANIFEST` cho đích chưa trả lời, `KEY_WRAP` (kèm `FILE_DONE` nếu đã phát xong) cho đích đang nhận; `FILE_ANNOUNCE` chưa có trả lời được gửi lại với `file_id` **mới** (relay có thể đã ghi nhận `file_id` cũ).
* Người nhận: câu trả lời gần nhất của từng file (`FILE_ACCEPT` khi chưa có `KEY_WRAP`, `FILE_REJECT`, `FILE_VERIFIED`).
* Chỉ khôi phục file của **lần vào phòng hiện tại** (`updated_at` ≥ `created_at` của phiên). File nhận ở lần vào trước chỉ còn trong màn hình "File tạm trong app": relay không coi ghế mới là đích của chúng nên sẽ trả `ERROR`.
* Host gửi lại `PEER_APPROVE` cho thành viên đã duyệt vừa vào lại. Thành viên **chưa duyệt** vào lại thì ghép đôi lại từ đầu, không bao giờ được coi là đã duyệt.

**Chủ file reload / tab bị hệ điều hành kill:** đối tượng `File` bị mất. App hiển thị "Chọn lại file để tiếp tục" và đối chiếu `size` và hash chunk 0 ([crypto-spec §5](../security/crypto-spec.md#5-mã-hóa-chunk)); `name` chỉ dùng khi chunk 0 chưa từng được mã hóa. Không so `last_modified`: trình duyệt Android có thể đưa một bản sao vừa tạo, mang thời gian (và có khi cả tên) khác. Hash từng chunk và hash cuối cùng xác nhận đúng file. Các chunk đã phát live chỉ được đọc lại để tính hash, không gửi lại.

## Hoàn tất & xác minh

1. Chủ file gửi `FILE_DONE` (hash mã hóa bằng `file_key`) sau khi gửi chunk cuối.
2. Người nhận còn thiếu chunk → `RESUME_REQUEST`; đủ → tính SHA-256 từ OPFS.
3. Hash khớp → `FILE_VERIFIED(ok=true)` → cho phép lưu / chia sẻ file. Không khớp → `FILE_VERIFIED(ok=false)`, xóa file trong OPFS, báo lỗi.
4. Chủ file giữ file cho tới khi mọi subscriber đã `FILE_VERIFIED`, rời phòng hoặc phòng đóng.
