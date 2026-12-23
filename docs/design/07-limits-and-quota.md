# 07 — Giới hạn Dung lượng & Quota

> Trạng thái: **Accepted v1.0** (sau Giai đoạn 0, 2026-12-17) · File cấu hình mẫu: [`config/relay.example.toml`](../../config/relay.example.toml)

Relay không có tài khoản người dùng ở MVP, nên giới hạn được áp theo **file**, **phòng**, **IP** (IPv4 theo từng IP, IPv6 gộp theo `/64`) và **ngân sách băng thông của server**. Mọi giá trị đọc từ `relay.toml` (ghi đè được bằng biến môi trường), đổi mà không cần sửa code.

Giá trị dưới đây được tính cho máy chủ mục tiêu ở [08-deployment](08-deployment.md) (**Oracle Cloud A1 — 1 OCPU / 6 GB RAM, egress miễn phí 10 TB/tháng cho cả tài khoản**) và cần chỉnh lại sau benchmark ở Giai đoạn 0.

## Cấu hình `relay.toml`

```toml
[transport]
wt_mode = "off"                     # off | opt_in | auto — WebTransport đang hoãn (ADR-0011): giữ "off" tới khi listener WT được gia cố
idle_timeout = "45s"                # kết nối không gửi gì trong chừng này bị đóng; client PING mỗi 15 s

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
retransmit_allowance = 0.5          # chủ file được upload tối đa 1,5 × (dung lượng × số đích) của các file đã announce

[room]
max_receivers         = 5           # đã đo: 1 → 5 dư CPU cả WS và WT (docs/plan/benchmarks/2026-12-17-docker-mac.md)
max_room_egress       = "30GiB"     # 5 GiB × 5 người + phần gửi lại
max_room_control_egress = "64MiB"   # bản tin điều khiển (manifest, ack, ...) tính riêng; vượt → đóng phòng. Phòng 5 GiB chỉ tốn vài MiB
max_room_lifetime     = "3h"
idle_ttl              = "15m"       # host chưa duyệt thành viên nào
disconnect_grace      = "10m"       # mất kết nối được giữ chỗ để resume (thành viên chưa duyệt thì mất chỗ ngay)
approval_timeout      = "2m"        # thành viên host chưa duyệt sau chừng này bị cho ra
max_pake_failures     = 3           # số mạng bị từ chối ghép đôi trước khi khóa phòng không nhận người mới (host mở lại được)
max_pairing_frames    = 16          # số PAKE_MSG / KEY_CONFIRM một thành viên được gửi trước khi được duyệt (mỗi lượt ghép 2 frame, thêm khi gửi lại hoặc host kết nối lại); quá thì bị ngắt kết nối
max_concurrent_senders = 2          # số chủ file truyền đồng thời trong 1 phòng (host + thành viên gửi ngược)
max_invites           = 10          # số lời mời riêng chưa dùng tối đa
default_send_policy   = "host_and_members"   # host_only | host_and_members  ("mesh": tương lai)

[capacity]
max_connections           = 2000
max_rooms                 = 1000    # mã phòng 4 số cho phép 10 000; giới hạn thấp hơn cho máy nhỏ
max_active_transfer_rooms = 20      # phòng đang truyền dữ liệu; vượt → SERVER_BUSY
per_receiver_queue        = "4MiB"
per_room_inbound          = "8MiB"  # chunk của chủ file chờ một phòng đang bị điều tiết / giữ lại; tính vào global_buffer
lag_timeout               = "2s"    # tổng thời gian 1 người nhận được giữ chân chủ file trước khi bị coi là tụt lại
stall_timeout             = "30s"   # người nhận duy nhất không lấy byte nào trong chừng này → relay ngắt kết nối (có thể reconnect rồi resume)
global_buffer             = "2GiB"  # chừa RAM cho OS, bộ đệm UDP/TCP của kernel và QUIC
failed_lookup_rate        = "300/min" # JOIN_ROOM tới mã không có phòng, của mọi client cộng lại; quá thì mọi lần tra phòng phải chờ

[bandwidth]
global_egress        = "400Mbit/s"  # ước lượng trước benchmark; chỉnh khi lên VPS (xem "Vì sao trần băng thông...")
room_egress_max      = "200Mbit/s"  # một phòng không chiếm quá nửa băng thông
# Các phòng đang truyền chia đều global_egress (fair share); phòng nhỏ không bị phòng lớn chèn.

[budget]                             # chống đốt hết 10 TB egress của tài khoản
monthly_egress       = "8TB"        # chừa ~2 TB an toàn cho các dịch vụ khác trong tài khoản
daily_egress         = "400GiB"     # 8 TB / 30 ≈ 270 GB/ngày, cho phép ngày cao điểm ×1,5
soft_threshold       = 0.8          # ≥ 80% → chế độ tiết kiệm
hard_threshold       = 1.0          # 100% → tạm dừng nhận phòng mới
billing_cycle_day    = 1            # ngày reset ngân sách tháng, khớp chu kỳ tính tiền Oracle
timezone             = "Asia/Ho_Chi_Minh"   # ngân sách ngày reset lúc 00:00
persist_interval     = "1m"         # ghi bộ đếm xuống đĩa; restart mất tối đa chừng này số liệu
saver_max_file_size   = "500MiB"    # giới hạn cho phòng tạo ở chế độ tiết kiệm
saver_max_receivers   = 3
saver_max_room_upload = "1GiB"

[per_ip]
max_open_rooms       = 5            # phòng mở cùng lúc từ một mạng: người chung Wi-Fi, hoặc chung IP của nhà mạng di động, dùng chung
max_connections      = 30           # kết nối WS/WT đang mở từ một mạng: cả phòng chung Wi-Fi là 6, còn chỗ cho reconnect và phòng thứ hai
daily_upload         = "10GiB"
daily_egress         = "40GiB"      # cần ~10 người dùng nặng mới hết ngân sách 1 ngày
room_create_rate     = "10/hour"
join_rate            = "30/min"
# Một thuê bao thường có cả một IPv6 /56 (256 mạng) hoặc /48: số phòng mở, số kết nối, dung lượng theo ngày và cả hai tần suất
# còn được đếm cho cả /56 và /48, tối đa bằng chừng này lần giới hạn của một mạng.
# Nhà mạng di động có thể xếp nhiều người lạ chung một /48: tăng lên nếu người dùng thật bị chặn.
ipv6_56_factor       = 4
ipv6_48_factor       = 16

[monitoring]
healthcheck_url      = ""           # ping mỗi healthcheck_interval khi relay chạy, vd https://hc-ping.com/<uuid>; là bí mật: đặt qua QQS_MONITORING__HEALTHCHECK_URL; rỗng: tắt
healthcheck_interval = "1m"         # tối thiểu 10 s
stuck_after          = "1m"         # phòng bận với một lệnh quá lâu chừng này là bị treo: ping thành /fail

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
* Thành viên gửi ngược cho host dùng **chung** `max_room_upload` / `max_room_egress` của phòng; quota `per_ip` tính theo IP của chính chủ file.


## Vì sao trần băng thông là 400 / 200 Mbit/s
Hai con số `[bandwidth]` là **ước lượng an toàn đặt trước benchmark**, chưa tính từ số đo:
* `global_egress = 400Mbit/s`: khoảng 40% card mạng ~1 Gbit/s của A1 1 OCPU (con số Oracle công bố, chưa đo), chừa chỗ cho chiều vào relay, TLS và dịch vụ khác trong tài khoản, lúc chưa biết 1 core chịu được bao nhiêu.
* `room_egress_max = 200Mbit/s`: một nửa `global_egress`, để một phòng lớn không chiếm hết server.

Benchmark sau đó ([2026-12-17](../plan/benchmarks/2026-12-17-docker-mac.md)) cho thấy:
* **CPU không phải giới hạn:** 1,2 Gbit/s ra tốn ~40–45% một core A1 với WebSocket (quy đổi từ M1). Lo ngại CPU khi đặt 400 Mbit/s là thừa.
* **Giới hạn thật là card mạng và ngân sách egress.** Chạy liên tục ở 400 Mbit/s đốt hết ngân sách một ngày (~270 GB) trong ~1,5 giờ; việc giữ ngân sách thuộc về chế độ tiết kiệm / tạm dừng ở trên, không thuộc trần băng thông.
* **Trần phòng ít khi chạm:** tải lên của người dùng (4G ~10–20 Mbit/s, cáp quang ~100 Mbit/s) thường thấp hơn 200 Mbit/s; chỉ chạm khi người gửi mạng mạnh gửi cho nhiều người (5 người nhận → ~40 Mbit/s mỗi người).

**Cách chỉnh khi relay lên VPS thật (Giai đoạn 3):**
1. Đo card mạng thật của máy bằng `iperf3` (bài B1 trong [test-plan](../plan/test-plan.md#2-benchmark-hạ-tầng-giai-đoạn-0)).
2. `global_egress` ≈ 70–80% số đo (vd đo 1 Gbit/s → 700–800 Mbit/s).
3. `room_egress_max` ≈ một nửa `global_egress` (vd 300–400 Mbit/s), giữ quy tắc một phòng không chiếm quá nửa.
4. Ghi số đo và giá trị mới vào `docs/plan/benchmarks/` và cập nhật mục này.

## Chế độ theo ngân sách băng thông

| Chế độ | Điều kiện | Giới hạn cho **phòng mới** |
| :--- | :--- | :--- |
| **Bình thường** | < 80% ngân sách ngày và tháng | như `relay.toml` |
| **Tiết kiệm** | ≥ `soft_threshold` ngân sách ngày *hoặc* tháng | `budget.saver_max_file_size`, `saver_max_receivers`, `saver_max_room_upload` (mặc định 500 MiB, 3 người, 1 GiB) |
| **Tạm dừng** | ≥ 100% ngân sách ngày *hoặc* tháng | phòng mới nhận `BUDGET_EXHAUSTED` kèm `retry_after`; **phòng đang truyền vẫn được chạy xong** (trong giới hạn `max_room_egress`) |

* Giới hạn đang áp dụng được gửi xuống client trong `limits` của `ROOM_JOINED`, nên UI hiển thị đúng mức hiện hành.
* Chế độ được chốt **lúc tạo phòng**: phòng giữ giới hạn của chế độ đó suốt đời, kể cả khi ngân sách đổi chế độ sau đó.
* Ngày tính theo giờ địa phương của `budget.timezone` (tên IANA, tzdb đóng gói trong binary); chu kỳ tháng bắt đầu lúc 00:00 ngày `billing_cycle_day`. `retry_after` của `BUDGET_EXHAUSTED` là thời gian tới lúc mọi ngân sách đã hết được reset.
* Bộ đếm ngày/tháng được ghi vào `<state_dir>/budget.json` mỗi `persist_interval` (ghi file tạm rồi đổi tên) và nạp lại khi khởi động; số liệu của kỳ đã qua bị bỏ.

## Kiểm tra ở nhiều lớp
1. **Client (trải nghiệm):** app của host chặn file vượt giới hạn **ngay khi chọn file** và báo rõ lý do ("File tối đa 2 GB"), không đợi upload rồi mới lỗi.
2. **Relay khi nhận `FILE_ANNOUNCE`:** kiểm tra `size ≤ max_file_size`, số file, tổng dung lượng phòng, quota IP, chế độ ngân sách; kiểm tra `total_chunks = ceil(size / chunk_size)` và `chunk_size` nằm trong `[chunk_size_min, chunk_size_max]`. Vượt → `FILE_ANNOUNCE_ACK(ok = false, code)` kèm mã lỗi bên dưới, file không được phép gửi. Số file và tổng dung lượng cộng dồn trên cả đời phòng.
   * Phòng chưa có file nào đang gửi thì cần một chỗ trong `max_active_transfer_rooms`; hết chỗ, hoặc dữ liệu đang chờ (hàng đợi dữ liệu và điều khiển của mọi người nhận cộng chunk chờ vào các phòng, tối đa `per_room_inbound` mỗi phòng) đã chạm `global_buffer`, → `SERVER_BUSY`. Phòng trả chỗ khi không còn file nào đang gửi (sau `FILE_DONE` / `CANCEL` / file bị dừng / chủ file rời đi) và không còn chunk nào chờ điều tiết. Phòng đang truyền vẫn announce thêm file được: chỉ chặn việc *bắt đầu* truyền, không cắt ngang. `/metrics` có `qqs_transfer_rooms` và `qqs_buffered_bytes`.
3. **Relay trong lúc truyền (không tin client):**
   * Chỉ chấp nhận `DATA_CHUNK` có `file_id` đã announce và `chunk_index < total_chunks`; `length ≤ chunk_size + 16 + 20`.
   * Đếm byte upload thực tế (phần mã hóa của `DATA_CHUNK`, không tính tag) và byte gửi ra (egress, cả frame) theo phòng, theo IP của chủ file và theo ngày/tháng của server.
   * Upload thật của phòng vượt `(1 + retransmit_allowance) ×` tổng (dung lượng × số đích) của các file đã announce (người bấm nhận sau khi phát xong cần riêng một bản, nên phải tính theo số đích; egress không tăng so với khi mọi người nhận cùng lúc và vẫn bị `max_room_egress` chặn), vượt `max_room_egress`, hoặc IP của chủ file vượt `per_ip.daily_egress` → relay dừng **file đó**: `CANCEL(file_id, reason = "quota")` từ relay (`peer_id = 0`) tới mọi đích, `ERROR` (`ROOM_QUOTA_EXCEEDED` / `IP_QUOTA_EXCEEDED`, kèm `file_id`, `retry_after` nếu có) tới chủ file. Phòng vẫn mở. File đã dừng thì dừng hẳn: relay từ chối mọi `KEY_WRAP` và `DATA_CHUNK` sau đó của file này (`PROTOCOL_VIOLATION`), muốn gửi lại phải announce một `file_id` mới.
   * **Bản tin điều khiển** (`MANIFEST`, `KEY_WRAP`, `CHUNK_ACK`, `ERROR`, ...) cũng tính vào ngân sách ngày/tháng của server và vào `daily_egress` của mạng người gây ra, nhưng không dừng file. Tổng do host và thành viên **đã duyệt** gây ra bị `max_room_control_egress` chặn: vượt → relay đóng phòng (`ROOM_CLOSED`, `reason = "quota"`). Người **chưa duyệt** không tính vào phòng (người lạ biết mã không làm phòng đóng được): gây ra quá 64 KiB thì chính kết nối của họ bị đóng. `CANCEL` của chủ file cho file đã dừng không được chuyển lại.
   * Ngân sách server chỉ chặn **phòng mới** (chế độ tạm dừng); phòng đang truyền chạy tiếp trong giới hạn `max_room_egress`.
   * Băng thông gửi ra được điều tiết bằng token bucket (`global_egress`, `room_egress_max`); điều tiết tạo backpressure ngược về host thay vì rớt dữ liệu:
     * Mỗi phòng **đang gửi dữ liệu** (có `DATA_CHUNK` trong 1 s gần nhất) nhận `min(room_egress_max, global_egress / số phòng đang gửi)`, tính theo byte gửi ra (một chunk × số người nhận).
     * Phòng vượt tốc độ thì **chunk chờ** trong hàng chờ của actor tới lượt được fan-out, giữ chỗ trong `per_room_inbound`; chỗ đó đầy thì transport của chủ file ngừng đọc. Không chunk nào bị bỏ vì điều tiết, và thời gian chờ này không tính vào `lag_timeout` của người nhận.
     * Actor không chờ ([ADR-0010](../adr/0010-room-actor-never-waits-while-handling-a-command.md)): frame điều khiển của phòng vẫn được xử lý ngay. Đo với 20 phòng × 5 người nhận ở 400 Mbit/s: `PING` → `PONG` qua phòng p99 12 ms (trước đó p99 14,7 s, vì frame điều khiển xếp hàng sau các chunk đang chờ, mỗi chunk tới ~2 s).
     * Phòng mới bắt đầu với 0 tín dụng; phòng im lặng tích được tối đa 50 ms tốc độ để gửi dồn. Đo: [benchmark 2026-12-18](../plan/benchmarks/2026-12-18-egress-pacing-mac.md).

**Theo IP** (IPv4 theo địa chỉ, IPv6 theo `/64`; không bao giờ ghi log IP):
* Cửa sổ 24 giờ cố định, bắt đầu từ lần dùng đầu tiên của mạng đó; hết cửa sổ thì `daily_upload` / `daily_egress` về 0.
* Với IPv6, `daily_upload` / `daily_egress` còn đếm cho cả `/56` và `/48`, tối đa `ipv6_56_factor` / `ipv6_48_factor` lần giới hạn của một mạng.
* `daily_upload` tính **lúc `FILE_ANNOUNCE`** (theo `size`); cùng lúc relay ước tính egress `size × số đích` và từ chối nếu vượt `daily_egress` → `FILE_ANNOUNCE_ACK(ok = false, IP_QUOTA_EXCEEDED)`.
* `max_open_rooms`: số phòng do mạng đó tạo còn đang mở; trả lại khi phòng đóng. Vượt → `POST /api/v1/rooms` trả `429 IP_QUOTA_EXCEEDED`. Đây là lý do duy nhất của mã này khi chưa ở trong phòng (hạn mức theo ngày chỉ chặn file), nên app báo “Đang mở quá nhiều phòng” chứ không báo hết lượt trong ngày.
* `max_connections`: số kết nối WS/WT đang mở từ mạng đó, cùng với `capacity.max_connections` cho cả relay. Đếm **trước** khi kết nối tốn gì (task, hàng đợi), nên mở hàng loạt socket không làm cạn máy. Vượt → WS upgrade trả `503 SERVER_BUSY` kèm `Retry-After`, WT trả `429`. Kết nối không gửi `HELLO` / `JOIN_ROOM` trong 5 s bị đóng và trả chỗ.
* `failed_lookup_rate`: mã phòng chỉ có 4 chữ số, nên nhiều mạng cùng đoán (mỗi mạng vẫn dưới `join_rate`) có thể dò ra phòng đang mở. Relay đếm chung mọi `JOIN_ROOM` và `POST /rooms/{code}/seat` tới mã không có phòng; khi vượt ngưỡng, mọi `JOIN_ROOM` nhận `ERROR RATE_LIMITED` (API `seat`: `429`) kèm `retry_after` cho tới khi bucket hồi lại. Đánh đổi: kẻ tấn công có nhiều IP có thể làm người thật phải chờ vào phòng một lúc, nhưng không dò được phòng nào; ngưỡng đặt rộng để người gõ nhầm mã không chạm tới.
* `room_create_rate`, `join_rate`: token bucket theo mạng (cho phép dồn tới `count` yêu cầu); với IPv6, mạng `/64` và khối `/56`, `/48` chứa nó đều phải còn token (khối `/56` có `ipv6_56_factor × count`, `/48` có `ipv6_48_factor × count`). Vì vậy một thuê bao có cả `/56` không có gấp 256 lần quota. Đếm số mạng bị từ chối ghép đôi (`max_pake_failures`) thì cả `/48` tính là một mạng. `JOIN_ROOM` quá nhanh → `ERROR RATE_LIMITED` kèm `retry_after` rồi đóng kết nối; reconnect cũng tính.
4. **Người nhận:** kiểm tra dung lượng trống (`navigator.storage.estimate()`) trước khi `FILE_ACCEPT`; không đủ → `FILE_REJECT` với lý do `insufficient_storage`.

## Mã lỗi
| `code` | Khi nào |
| :--- | :--- |
| `FILE_TOO_LARGE` | File vượt `max_file_size` (của chế độ hiện hành) |
| `TOO_MANY_FILES` | Vượt `max_files_per_room` |
| `ROOM_QUOTA_EXCEEDED` | Vượt tổng upload / egress / thời gian sống của phòng, hoặc vượt `max_invites` lời mời chưa dùng |
| `ROOM_FULL` | Đủ `max_receivers` |
| `ROOM_LOCKED` | Host đã khóa phòng |
| `IP_QUOTA_EXCEEDED` | Vượt hạn mức theo IP (kèm `retry_after`) |
| `RATE_LIMITED` | Tạo phòng / vào phòng quá nhanh |
| `SERVER_BUSY` | Hết `global_buffer`, `max_connections` (cả relay hoặc một mạng), `max_rooms`, `max_active_transfer_rooms` hoặc `max_concurrent_senders` của phòng |
| `BUDGET_EXHAUSTED` | Hết ngân sách egress ngày / tháng (kèm `retry_after`) |
| `PROTOCOL_VIOLATION` | Frame sai định dạng, chunk không hợp lệ, thiếu / sai `host_token` |
| `ORIGIN_NOT_ALLOWED` | Header `Origin` không nằm trong `server.allowed_origins` |
| `INVITE_INVALID` | `invite_id` lạ / đã dùng / đã thu hồi, hoặc không có lời mời khi mã chung bị tắt |
| `POLICY_VIOLATION` | Bản tin / `targets` không được phép theo `send_policy` của phòng |
| `POLICY_NOT_SUPPORTED` | Yêu cầu `send_policy` relay chưa hỗ trợ (`mesh`) |

## Triển khai trong code
* **Bộ đếm theo phòng** nằm trong room actor (không cần lock).
* **`QuotaManager`** (`quota/ip.rs`) giữ bộ đếm theo IP (cửa sổ 24 giờ, `Mutex<HashMap<IpPrefix, Usage>>`, chỉ khóa trong vài phép tính, dọn mỗi `persist_interval`) và rate limit (`quota/rate.rs`, token bucket tự viết); **`BudgetManager`** (`quota/budget.rs`) giữ bộ đếm egress ngày/tháng bằng atomic, chế độ tính khi đọc, ghi đĩa định kỳ (`quota/store.rs`).
* Module `quota` là module lá: thời gian được truyền vào, nên mọi luật test được không cần socket hay đồng hồ thật.
* **Token bucket** (`quota/pacer.rs`): `EgressPacer` dùng chung giữ tốc độ và số phòng đang gửi (atomic); mỗi room actor có một `RoomPacer` (không khóa), trả lại phần chia của mình sau 1 s im lặng hoặc khi phòng đóng.
* Về sau có thể chuyển bộ đếm sang Redis khi chạy nhiều relay, có tài khoản hoặc gói trả phí.
