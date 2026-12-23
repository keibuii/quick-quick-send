# 05 — Thiết kế Relay Server (`crates/qqs-relay`)

> Trạng thái: **Accepted v1.0** (sau Giai đoạn 0, 2026-12-17) · Liên quan: [02-room-model](02-room-model.md), [07-limits-and-quota](07-limits-and-quota.md)

## 1. Cấu trúc crate

```text
crates/
├── qqs-protocol/            # lib: header, MsgType, codec, schema JSON, validate — không phụ thuộc tokio
│   └── src/{lib.rs, frame.rs, msg.rs, codec.rs, error.rs}
└── qqs-relay/               # bin
    └── src/
        ├── main.rs          # đọc args / config, dựng runtime (runtime.worker_threads), chọn server hay bench
        ├── server.rs        # khởi động production: dựng state từ config, mở listener WS (TCP) + WT (UDP)
        ├── bench.rs         # bản benchmark (không --config): cờ dòng lệnh, cert tự ký, không kiểm tra Origin
        ├── config/          # relay.toml: mod.rs (struct), env.rs (QQS_* ghi đè), units.rs (đơn vị), validate.rs
        ├── tls.rs           # một chứng chỉ cho cả rustls (TCP) và wtransport (UDP); tự ký khi dev
        ├── origin.rs        # OriginPolicy (server.allowed_origins) dùng chung cho REST, WS, WT
        ├── session.rs       # HELLO → JOIN_ROOM → chuyển frame vào room actor; khi kết nối đóng: chuyển nốt frame điều khiển đã nhận (CLOSE_ROOM, LEAVE_ROOM), flush ERROR
        ├── outbound.rs      # hàng đợi gửi theo kết nối: làn điều khiển + làn dữ liệu giới hạn byte
        ├── wt.rs            # WebTransport: control bi-stream + uni-streams dữ liệu
        ├── ws.rs            # WebSocket qua axum: HTTP/1.1 Upgrade (RFC 6455), không bật WS qua HTTP/2 (RFC 8441)
        ├── http/            # api.rs (GET /api/v1/limits, POST /api/v1/rooms), ops.rs (/healthz, /metrics),
        │                    # origin.rs (middleware Origin + CORS), seat.rs (hỏi chỗ còn giữ không), error.rs (body lỗi) — API: 09-api-and-data-flow
        ├── room/
        │   ├── mod.rs       # RoomCmd, RoomHandle, Joined / JoinError
        │   ├── registry.rs  # DashMap<RoomCode, RoomHandle>, tạo phòng (mã 4 số ngẫu nhiên, max_rooms)
        │   ├── token.rs     # bí mật 256-bit (host_token), so sánh thời gian hằng
        │   ├── limits.rs    # FileLimits, giới hạn chế độ tiết kiệm, limits gửi cho client
        │   ├── policy.rs    # hàm thuần: ai gửi được bản tin nào tới ai (duyệt, lệnh chỉ host, send_policy) và targets hợp lệ
        │   ├── actor.rs     # vòng lặp actor, hẹn giờ (idle_ttl, max_room_lifetime, grace), định tuyến qua policy
        │   └── actor/
        │       ├── membership.rs # join / reconnect (session_token), duyệt, kick, khóa, hết hạn, đóng phòng
        │       ├── invites.rs    # lời mời riêng (giữ / dùng / trả lại), shared_code, max_invites
        │       ├── peer.rs       # một chỗ ngồi: kết nối hiện tại (ConnId), token, trạng thái duyệt, lời mời, grace
        │       ├── announce.rs   # FILE_ANNOUNCE: send_policy, giới hạn file / phòng, max_concurrent_senders
        │       ├── files.rs      # bảng file (owner_peer, targets, subscribers), định tuyến KEY_WRAP / MANIFEST / phản hồi / CANCEL
        │       ├── usage.rs      # bộ đếm của phòng; dừng file vượt retransmit_allowance / max_room_egress / quota IP
        │       └── fanout.rs     # hàng đợi theo người nhận, chính sách tụt lại
        ├── quota/           # module lá: thời gian truyền vào, test không cần đồng hồ thật
        │   ├── mod.rs       # IpPrefix (IPv4 / IPv6 /64), QuotaError, Quotas::maintain (dọn + ghi đĩa)
        │   ├── ip.rs        # QuotaManager theo IP: cửa sổ 24 giờ, max_open_rooms (OpenRoom), rate limit
        │   ├── rate.rs      # token bucket theo mạng (room_create_rate, join_rate)
        │   ├── pacer.rs     # điều tiết egress: chia đều global_egress, trần room_egress_max
        │   ├── budget.rs    # BudgetManager: egress ngày / tháng, chế độ, retry_after
        │   ├── period.rs    # ngày địa phương (budget.timezone) và chu kỳ billing_cycle_day
        │   └── store.rs     # <state_dir>/budget.json
        └── metrics.rs
```

## 2. Mô hình task

```mermaid
flowchart LR
    C["Conn task (mỗi kết nối)<br/>đọc frame, validate header"] -->|"RoomCmd"| A["Room actor<br/>định tuyến, đếm byte"]
    A -->|"Outbound"| W["Writer task (mỗi kết nối)<br/>token bucket, ghi ra transport"]
    A -.->|"reply (vd Join)"| C
```

* **Conn task:** đọc frame từ transport, kiểm tra header & giới hạn, gửi `RoomCmd` vào actor. Một kết nối = 1 reader task + 1 writer task. Trước khi chuyển một `DATA_CHUNK`, session xin chỗ bằng đúng số byte của chunk trong hạn mức đầu vào của phòng (`capacity.per_room_inbound`, mặc định 8 MiB); chỗ được trả khi actor xử lý xong chunk. Chờ chỗ thì ngừng đọc kết nối đó, tức là giữ chân người gửi. Byte giữ chỗ được đếm vào `global_buffer`, nên chunk dồn trước một phòng đang bị điều tiết vẫn nằm trong sổ sách; ngoài sổ chỉ còn vài frame mỗi kết nối (kênh reader → session giữ 2 frame). Trong lúc chờ chỗ, reader kẹt ở frame đang cầm nên không thấy transport đã đóng; vì vậy reader hoặc writer kết thúc (writer ghi lỗi, WT: kết nối QUIC đóng) là đóng `Outbound` ngay, và session đang chờ chỗ thấy điều đó rồi rời phòng.
* **Room actor:** sở hữu toàn bộ `RoomState`, xử lý tuần tự → **không lock**. Không bao giờ `await` I/O mạng trực tiếp trong actor; chỉ đẩy vào hàng đợi outbound (`try_send` + chính sách đầy). Không chờ trong lúc xử lý một lệnh ([ADR-0010](../adr/0010-room-actor-never-waits-while-handling-a-command.md)): chunk vượt nhịp điều tiết vào hàng chờ của actor kèm thời điểm được gửi (vẫn giữ chỗ trong `per_room_inbound`), thời điểm đầu hàng là một timer trong vòng `select`, nên frame điều khiển được xử lý ngay. Chúng có thể vượt chunk đang chờ; riêng `FILE_DONE` được giữ sau các chunk đang chờ của chính chủ file, vì người nhận hỏi bù ngay sau khi thấy nó. Chunk của file đã dừng / bị hủy bị bỏ khi tới lượt.
* **Writer task:** rút hàng đợi outbound của peer, ghi ra transport. Điều tiết egress (token bucket) nằm trong actor: chunk chờ phần băng thông của phòng trong hàng chờ của actor trước khi được fan-out.
* **Registry:** `DashMap` chỉ dùng tra cứu `room_code → RoomHandle`; không giữ guard qua `.await`.

```rust
enum RoomCmd {
    Join { peer: PeerInit, reply: oneshot::Sender<Result<Joined, RelayError>> },
    Frame { from: PeerId, frame: Frame },          // Frame chứa Bytes (zero-copy)
    Disconnected { peer: PeerId },
    Tick,                                           // TTL, grace, lagging timeout
}
```

## 3. Chính sách gửi & bảng file

* `RoomState.files: HashMap<FileId, FileEntry { owner_peer, targets, size, total_chunks, subscribers, bytes_in, bytes_out }>`.
* Mọi kiểm tra quyền đi qua một hàm thuần `policy::check(send_policy, &RoomState, from, &msg) -> Result<Route, RelayError>` — test được không cần mạng; thêm `mesh` sau này chỉ sửa module này.
* Bản tin phản hồi file (`FILE_ACCEPT`, `CHUNK_ACK`, `RESUME_REQUEST`, `FILE_VERIFIED`, ...) được định tuyến tới `owner_peer` của `file_id`.
* `invites: HashSet<InviteId>` + cờ `shared_code` kiểm tra ở `JOIN_ROOM`; chỉ host sửa qua `INVITE_UPDATE`.
* `max_concurrent_senders`: số `owner_peer` khác nhau đang có file chưa xong.

## 4. Fan-out & hàng đợi

* `DATA_CHUNK` broadcast: payload là `Bytes`; clone chỉ tăng refcount, không copy dữ liệu.
* Mỗi người nhận có `OutboundQueue { bytes_in_queue, limit = per_receiver_queue }`.
* Chính sách đầy hàng đợi ([04-transfer-and-resume](04-transfer-and-resume.md)): mỗi subscriber được giữ chân chủ file tổng cộng tối đa `lag_timeout` (~2 s, nợ giảm 10% theo thời gian) → quá hạn đánh dấu `Lagging`, bỏ qua chunk broadcast cho người đó tới khi hàng đợi < 50%. Nếu không subscriber nào nhận được chunk (tất cả đều chậm) thì chỉ backpressure, không đánh dấu ai, nhưng chờ tối đa `stall_timeout` (30 s): người nhận không lấy byte nào trong chừng đó bị coi là kẹt, relay đóng kết nối của họ (họ giữ chỗ trong `disconnect_grace`, reconnect rồi resume) để phòng không đứng mãi. Từ lúc relay đóng kết nối, hàng đợi của họ báo `Closed` ngay, kể cả khi writer còn kẹt trong lệnh ghi: các chunk sau không chờ họ nữa (nếu chờ, actor sẽ quay vòng và chiếm hết thread của relay). Người chờ là **chunk**, không phải actor ([ADR-0010](../adr/0010-room-actor-never-waits-while-handling-a-command.md)): chunk chưa vào được hàng đợi của ai đó đợi ở đầu hàng chờ của actor (các chunk sau xếp sau nó, giữ chỗ trong `per_room_inbound`, nên chủ file vẫn bị giữ chân như trước); actor được đánh thức khi hàng đợi đó vơi, người đó rời đi / bị kick, hoặc tới hạn, và vẫn xử lý frame điều khiển trong lúc ấy. Kick, `CANCEL` hay file bị dừng có tác dụng ngay với chunk đang đợi.
* Phát hiện peer chết: kết nối không gửi frame nào trong `transport.idle_timeout` (45 s; client `PING` mỗi 15 s) bị đóng, như khi client tự rời; mỗi bước bắt tay (`HELLO`, `JOIN_ROOM`, stream điều khiển của WT) chờ tối đa 5 s. Nếu không, một điện thoại mất mạng mà không gửi FIN sẽ trông như còn kết nối tới khi TCP bỏ cuộc (~15 phút). Ngoài ra relay gửi WebSocket ping (khung điều khiển RFC 6455, trình duyệt tự trả pong, không phải `PING` của giao thức) mỗi `idle_timeout / 3`: peer đã đóng socket thì lần ghi đó lỗi và kết nối bị đóng ngay, kể cả khi relay không có gì khác để gửi cho họ và reader đang kẹt chờ chỗ cho một chunk. Pong không tính là hoạt động, nên `idle_timeout` vẫn đóng client ngừng gửi.
* Bản tin điều khiển có hàng đợi ưu tiên riêng, không bị chặn bởi dữ liệu. Bản tin điều khiển không bao giờ bị bỏ: làn điều khiển của peer đầy (256 frame hoặc 1 MiB, tính vào `global_buffer`) nghĩa là peer không đọc gì nữa, relay đóng kết nối của peer đó (họ reconnect rồi resume) thay vì để họ lệch trạng thái với phòng.
* Người chưa được duyệt (ai biết mã phòng cũng vào được) chỉ được gửi frame ghép đôi nhỏ (payload ≤ 64 B: `PAKE_MSG` của thành viên 34 B, `KEY_CONFIRM` 32 B) và tối đa `room.max_pairing_frames`; quá thì relay đóng kết nối, để không ai làm nghẽn làn điều khiển của host.
* `FILE_DONE` của chủ file xếp hàng sau các chunk đang chờ của họ (điều tiết, hoặc người nhận đầy): relay kiểm tra nó ngay khi nhận, và một `FILE_DONE` lặp lại (cùng file, cùng đích) thay cho cái đang chờ, nên hàng chờ không phình được.
* Phòng chỉ thôi tự đóng sau `idle_ttl` khi host đã **duyệt** một thành viên: người lạ biết mã vào phòng không giữ được phòng mở.
* Gửi lại riêng (`peer_id = X`) ưu tiên thấp hơn broadcast.

## 5. Quota & ngân sách

* Bộ đếm theo phòng nằm trong `RoomState`.
* `QuotaManager` (IP) và `BudgetManager` (egress ngày / tháng) dùng atomic counters, dùng chung qua `Arc`.
* `BudgetManager` ghi `state/budget.json` mỗi `persist_interval` (ghi file tạm rồi `rename` để an toàn), nạp lại khi khởi động.
* Chi tiết giới hạn: [07-limits-and-quota](07-limits-and-quota.md).

## 6. Xử lý lỗi

* `qqs-protocol`: `thiserror`, lỗi giải mã có kiểu rõ ràng (`FrameTooLarge`, `UnknownVersion`, ...).
* `qqs-relay`: `RelayError` ánh xạ 1-1 sang `code` trong bản tin `ERROR` ([03-wire-protocol](03-wire-protocol.md)).
* Lỗi của một kết nối **không bao giờ** làm sập actor hay process; panic trong task được bắt và ghi log.

## 7. Quan sát (observability)

* `tracing` ghi phòng bằng một số thứ tự cấp lúc tạo phòng (`room = 17`), không bao giờ bằng `room_code`: mã chỉ có 10⁴ giá trị nên băm cũng dò lại được. **Không log** IP thô, `device_name`, `session_token`, `host_token`. Các kiểu chứa token hay `device_name` có `Debug` tự viết bỏ các trường đó, để một `{:?}` thêm sau này cũng không làm lộ.
* `/healthz` và `/metrics` nằm ngoài bước lấy IP từ `X-Forwarded-For`: `metrics_allow` so với địa chỉ thật của socket, vì một proxy tin cậy chỉ chuyển tiếp địa chỉ client tự khai.
* `/metrics` (Prometheus): xem danh sách ở [08-deployment](08-deployment.md#giám-sát).
* `/healthz`: trả 200 khi listener WT/WS đang chạy và `BudgetManager` đã nạp trạng thái.

## 8. Khởi động & dừng

* Khởi động: đọc & validate `relay.toml` → nạp budget → mở listener WS (TCP) và WT (UDP) → sẵn sàng.
* Dừng (`SIGTERM`): ngừng nhận phòng mới → gửi `ERROR SERVER_BUSY` cho phòng mới → chờ tối đa 30 s cho phòng đang truyền → ghi budget → thoát.
* Nạp lại chứng chỉ TLS: theo dõi file cert (hoặc `SIGHUP`) và áp cho kết nối mới.

## 9. Kiểm thử

* Unit: codec + test vectors, `RoomState` (thuần, không I/O), chính sách fan-out, quota.
* Integration (`src/e2e/`): relay dựng như `--config` trên socket thật + client giả lập từ thư viện `qqs-loadtest` (dev-dependency): 1 host + 5 thành viên đúng từng byte, thành viên chậm, rớt mạng rồi vào lại bằng `session_token`, `ROOM_FULL`, `FILE_TOO_LARGE`. Kick, lời mời, `send_policy` và quota đã có test ở mức actor (`room/actor/tests/`) và REST (`http/tests.rs`). Chỉ WebSocket; WebTransport kiểm bằng `qqs-loadtest --transport wt`.
* Load / benchmark: [test-plan](../plan/test-plan.md).
