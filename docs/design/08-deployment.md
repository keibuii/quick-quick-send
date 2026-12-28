# 08 — Triển khai, Hiệu năng & Vận hành

> Trạng thái: **Accepted v1.0** (sau Giai đoạn 0, 2026-12-17) · File liên quan: [`deploy/`](../../deploy), [`config/relay.example.toml`](../../config/relay.example.toml)

## Máy chủ mục tiêu
* **Oracle Cloud Always Free — `VM.Standard.A1.Flex`, 1 OCPU (Arm Ampere, 1 core) / 6 GB RAM**, Ubuntu aarch64.
* **Region Singapore** (RTT từ Việt Nam ~30–50 ms).
* Egress miễn phí **10 TB/tháng cho cả tài khoản** → được quản lý bằng `[budget]` ở [07-limits-and-quota](07-limits-and-quota.md).
* MVP chạy **1 instance** (state trong RAM).

## Hiệu năng ước tính (từ [benchmark Giai đoạn 0](../plan/benchmarks/2026-12-17-docker-mac.md), cần xác nhận trên A1)
Mỗi byte file, relay **nhận 1 lần và gửi ra N lần** (N = số người nhận), mỗi lần đều mã hóa/giải mã TLS hoặc QUIC → tải CPU ∝ `kích thước × (1 + N)`.

| Thành phần | Ước tính | Nút thắt? |
| :--- | :--- | :--- |
| Mạng VM | ~1 Gbit/s (shape Flex, cần đo) | Ít khi |
| CPU — WebSocket (TLS/TCP) | 1,2 Gbit/s ra ≈ 40–45% một core A1 (đo 23% trên M1, hệ số 0,5–0,6) | Không — mạng 1 Gbit/s chạm trước |
| CPU — WebTransport/QUIC (user-space) | 1,2 Gbit/s ra ≈ 55–65% một core A1 (đo 33% trên M1); ~2× CPU/GB so với WS | Không ở tải dự kiến |
| RAM 6 GB | `global_buffer` 2 GiB → hàng trăm người nhận đồng thời | Không |
| Ngân sách egress 8 TB/tháng | trung bình ~25 Mbit/s liên tục | **Giới hạn dài hạn** |

| Tình huống (VN → Singapore) | Nút thắt | Thời gian ước tính |
| :--- | :--- | :--- |
| 10 ảnh × 5 MB, 1 người nhận, Wi-Fi | Upload người gửi | 5–10 giây |
| 1 GB, 1 người nhận, host Wi-Fi (80–150 Mbit/s) | Upload người gửi | 1–2 phút |
| 1 GB, 1 người nhận, host 4G (15–30 Mbit/s) | Upload người gửi | 5–9 phút |
| 1 GB, 5 người nhận, host Wi-Fi 100 Mbit/s | Upload người gửi (relay gửi ra 500 Mbit/s, dư CPU) | ~1,5 phút |
| Kết nối + ghép đôi + bắt đầu truyền | Vài RTT | < 0,5–1 giây |

* Relay chịu ~**5–10 phòng chạy hết tốc độ** cùng lúc (host 4G, 1–2 người nhận); vượt mức đó các phòng **chia băng thông**, không lỗi.
* WebTransport tốn ~2× CPU/GB so với WebSocket nhưng vẫn dư ở tải dự kiến; lợi thế của QUIC nằm ở mạng mất gói (mất 1% → nhanh hơn WS 2–4×). Chọn transport theo [ADR-0009](../adr/0009-websocket-default-webtransport-opt-in.md).
* Phía trình duyệt (AES-GCM Web Crypto, SHA-256 WASM, OPFS) xử lý hàng trăm MB/s → không phải nút thắt ở tốc độ < 100 Mbit/s.

## Tối ưu cho 1 core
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

## Triển khai
* **Build** cho `aarch64-unknown-linux-gnu` (`rustls`, `quinn`/`wtransport` chạy tốt trên Arm, có tăng tốc AES phần cứng). Đóng gói bằng Docker / script để chuyển máy nhanh khi cần.
* **Docker sau Caddy có sẵn (cách triển khai hiện tại):** [`deploy/docker/`](../../deploy/docker/README.md), lệnh `./qqs.sh setup | config | start | stop | restart | update | rollback | status | logs`.
  * Push tag `v*` → CI qua hết → GitHub Actions build image (amd64 + arm64) lên `ghcr.io` và tạo release kèm `quickquicksend.tar.gz` gồm script và file Compose (`.github/workflows/release.yml`). Bộ này cũng nằm trong image web (`/kit`) để `update` thay script khớp phiên bản.
  * `setup` tạo `.env` (domain, Caddy) và `relay.toml` (chỉ ghi các giới hạn muốn đổi, chồng lên mặc định trong image qua `--config` lặp lại). `restart` kiểm tra `relay.toml` trước khi dừng bản đang chạy.
  * Hai container: `qqs-relay` (HTTP thường, `server.tls = false`) và `qqs-web` (file tĩnh + CSP). Web app tách khỏi relay theo TH-13; cùng máy chủ nên chỉ chống được việc relay bị chiếm, không chống được việc cả máy bị chiếm.
  * Caddy chuyển `/api/*`, `/v1/*` tới relay, phần còn lại tới web; chung một origin.
  * Relay lấy IP thật từ `X-Forwarded-For`, chỉ khi kết nối đến từ `server.trusted_proxies`. Vì vậy cổng của relay không được mở ra internet.
  * Caddy chạy trong container: relay và web vào thẳng network của Caddy (`QQS_CADDY_NETWORK`, hỏi lúc `setup`), và relay chỉ tin subnet của network đó. Network đã có sẵn trong Compose của Caddy nên tạo lại container nào cũng không mất kết nối. Nên dùng một network chỉ có Caddy và QuickQuickSend: container khác trên đó gọi thẳng được relay và tự khai `X-Forwarded-For` để lách giới hạn theo IP.
  * Caddy chạy trên máy: cổng chỉ mở ở `127.0.0.1`, network của Compose chỉ có hai container của QuickQuickSend.
  * Caddy chạy ở máy chủ khác, nối qua mạng riêng (`listen` + `caddy-ip`, phải đặt cả hai): cổng chỉ mở ở IP private `listen` (script từ chối IP public), relay chỉ tin `X-Forwarded-For` từ đúng `caddy-ip`. Tường lửa của nhà cung cấp chỉ cho `caddy-ip` vào hai cổng này, vì cổng do Docker mở không đi qua `ufw`. Đoạn này là HTTP thường: relay vốn không được tin cậy nên nội dung và tên file vẫn an toàn, nhưng `session_token` và metadata thì lộ với ai nghe được mạng đó.
  * Base image trong `Dockerfile` được ghim theo digest; Dependabot cập nhật digest hằng tuần.
  * `wt_mode = "off"`: Caddy không chuyển tiếp WebTransport. Muốn bật thì relay cần cổng UDP riêng và chứng chỉ riêng (giai đoạn 3).
  * Nhận `SIGTERM` thì relay ghi lại số egress đã dùng rồi thoát. Phòng nằm trong RAM nên đổi phiên bản là mất phòng đang mở.
* **Không qua proxy (systemd):** các mục dưới đây.
* **Mở cổng ở 2 nơi:** `443/TCP` và `443/UDP` trong VCN Security List / NSG **và** trong `iptables` của OS (image Ubuntu của Oracle chặn sẵn). SSH giới hạn theo IP.
* Relay phải **lắng nghe trực tiếp 443/UDP** — nginx và phần lớn CDN/reverse proxy không proxy được WebTransport. Nếu 443/TCP đứng sau proxy, lấy IP thật từ header tin cậy để tính quota.
* **TLS** Let's Encrypt; có cơ chế **nạp lại chứng chỉ** khi gia hạn (hoặc restart có kiểm soát). Môi trường dev: `serverCertificateHashes` (cert ECDSA, hạn ≤ 14 ngày).
* **Tài khoản Oracle:** nâng lên **Pay As You Go** (vẫn miễn phí trong hạn mức) để tránh instance Always Free bị thu hồi khi tải thấp; `[budget]` ngăn phát sinh phí vượt 10 TB.
* Frontend PWA là file tĩnh: phục vụ từ relay hoặc từ hosting tĩnh miễn phí.
  * Mặc định app gọi relay ở **cùng origin**. Khác origin thì build với `VITE_RELAY_URL=https://relay.<domain>`, thêm origin của app vào danh sách cho phép của relay và `connect-src` của CSP.
  * Link mời có dạng `/r/<mã phòng>#...`: hosting phải trả `index.html` cho `/r/*`.

## Giám sát
* **Metrics:** số phòng / phòng đang truyền, người nhận mỗi phòng, kết nối theo transport (WT/WS), throughput vào/ra, CPU, bộ nhớ hàng đợi, số người "tụt lại", số lần bù chunk, PAKE thất bại, vượt quota theo loại, **egress đã dùng trong ngày/tháng và chế độ ngân sách hiện hành**.
* **Cảnh báo:** relay hoặc cả máy ngừng hoạt động. Relay tự ping `monitoring.healthcheck_url` (một check của healthchecks.io) mỗi `healthcheck_interval` (1 phút) trong một task riêng, không đụng tới các phòng; ping ngừng thì healthchecks.io báo. URL là bí mật (ai có nó cũng ping giả được): không ghi log, không in trong lỗi config, đặt qua biến môi trường; với Docker nằm trong `.env` (`healthcheck-url`, xem [deploy/docker](../../deploy/docker/README.md#health-checks)). Trước mỗi lần ping, task kiểm tra heartbeat của các phòng: mỗi room actor ghi lúc bắt đầu một lệnh (`busy_since`) và xóa khi xong; phòng bận với một lệnh quá `monitoring.stuck_after` (1 phút) là bị treo; actor không chờ người nhận hay điều tiết trong lúc xử lý một lệnh ([ADR-0010](../adr/0010-room-actor-never-waits-while-handling-a-command.md)), nên lệnh nào cũng xong trong vài mili giây, khi ấy ping thành `<url>/fail` kèm lý do (số phòng, không có mã phòng) và healthchecks.io báo ngay. Phòng chờ lệnh không bao giờ bị coi là treo: nếu tokio không đánh thức được nó thì task ping cũng đứng và ping ngừng. Actor panic giữa lệnh vẫn giữ `busy_since`, nên cũng bị báo. Số phòng treo có trong `/metrics` (`qqs_rooms_stuck`). Hạn chế: chưa kiểm tra listener (cạn fd) và độ trễ runtime; lỗi phía trước relay (Caddy, TLS, DNS) cần probe từ ngoài. Chưa có: egress tháng đạt 70% / 80% / 100% (số liệu đã có trong `/metrics`: `qqs_budget_monthly_egress_bytes`, `qqs_budget_monthly_limit_bytes`), CPU > 80% kéo dài.

## Checklist triển khai lần đầu (không qua proxy, systemd)

Triển khai bằng Docker sau Caddy thì theo [`deploy/docker/`](../../deploy/docker/README.md); khi đó chỉ Caddy cần mở cổng ra internet. Bước 5–7 dưới đây, và `443/UDP`, chỉ dành cho relay nhận kết nối trực tiếp.

1. Tạo instance `VM.Standard.A1.Flex` 1 OCPU / 6 GB, Ubuntu aarch64, region Singapore; nâng tài khoản lên Pay As You Go.
2. Gán IP public tĩnh (reserved), trỏ DNS `relay.<domain>` (A record).
3. Security List / NSG: mở `443/TCP`, `443/UDP`; `22/TCP` chỉ cho IP quản trị.
4. Trong VM: mở `iptables` tương ứng (xem `deploy/oracle/`), áp `deploy/sysctl/99-quickquicksend.conf`.
5. Cài chứng chỉ Let's Encrypt (certbot standalone / DNS-01), cấu hình hook nạp lại cert.
6. Copy binary `aarch64` + `relay.toml` (từ `config/relay.example.toml`), cài service `deploy/systemd/`.
7. Kiểm tra: `curl https://relay.<domain>/healthz`, kết nối WT và WS từ trình duyệt, `/metrics`.
8. Cấu hình cảnh báo: relay down qua healthchecks.io (`monitoring.healthcheck_url`, Docker: `./qqs.sh config healthcheck-url=...`); sau này thêm egress tháng 70 / 80 / 100%, CPU > 80%.
