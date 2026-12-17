# Benchmark 2026-12-17 — Docker trên Mac (Giai đoạn 0.5)

Kết quả đo relay tối thiểu (`crates/qqs-relay`) bằng `qqs-loadtest`, chạy theo [test-plan §2](../test-plan.md#2-benchmark-hạ-tầng-giai-đoạn-0). Số liệu gốc: [`2026-12-17-docker-mac.jsonl`](2026-12-17-docker-mac.jsonl). Cách chạy lại: `deploy/bench/run.sh`.

## Môi trường
* Apple M1, Docker qua Colima: VM 2 vCPU / 2 GB. Relay ghim `cpuset 0`, giới hạn 1,5 GB RAM. Loadtest (host + mọi người nhận) ghim `cpuset 1`.
* Lưu lượng đi qua mạng bridge trong VM, không qua bộ lọc mạng của macOS. Chỉ bắt đầu đo khi load của Mac < 3 và Defender đã ngừng quét.
* Chunk 1 MiB, hàng đợi 4 MiB cho mỗi người nhận, `lag_timeout` 2 s. Payload là byte ngẫu nhiên có kích thước giống chunk đã mã hoá; không chạy crypto thật.
* Profile mạng (`tc netem` trên cả hai container, nên mỗi chiều chịu một nửa): **sạch**; **RTT 40 ms + mất 1%**; **RTT 40 ms + mất 0,1%**. Mất gói của netem là ngẫu nhiên độc lập; mất gói trên 4G thật thường dồn thành cụm và phần lớn đã được tầng link gửi lại.

## Kết quả

### Mạng sạch (file 2 GiB)
| Bài | Tốc độ mỗi người nhận | Egress relay | CPU relay | CPU relay / GB ra | CPU client |
| :--- | ---: | ---: | ---: | ---: | ---: |
| WS 1→1 | 9 572 Mbit/s | 9,6 Gbit/s | 99% | 0,8 s | 102% |
| WS 1→5 | 3 464 Mbit/s | 17,3 Gbit/s | 97% | 0,4 s | 100% |
| WT 1→1 | 4 800 Mbit/s | 4,8 Gbit/s | 97% | 1,6 s | 99% |
| WT 1→5 | 1 453 Mbit/s | 5,8 Gbit/s | 75% | 1,0 s | 75% |

Client cũng chạy đầy 1 core, nên các số này là **cận dưới** của relay. Số đáng tin là **CPU / GB**: WT tốn khoảng **gấp 2 lần** WS.

### 20 phòng đồng thời (B4: host 30 Mbit/s, 2 người nhận, mạng sạch)
| | Egress | CPU relay | RSS |
| :--- | ---: | ---: | ---: |
| WS | 1,2 Gbit/s | 23% | 71 MB |
| WT | 1,2 Gbit/s | 33% | 150 MB |

Áp hệ số 0,5–0,6 (core A1 chậm hơn M1, xem [roadmap](../roadmap.md)): trên A1 1 OCPU, 1,2 Gbit/s sẽ tốn khoảng **40–45% CPU với WS** và **55–65% với WT**. Mức này đã vượt card mạng 1 Gbit/s của shape 1 OCPU, và vượt xa mức trung bình mà 10 TB/tháng cho phép (~30 Mbit/s). Vậy **CPU không phải giới hạn chính; băng thông và ngân sách egress mới là giới hạn.**

### Mạng mất gói (RTT 40 ms), 1 người nhận, lặp 3 lần
| Profile | WS (Mbit/s) | WT (Mbit/s) |
| :--- | :--- | :--- |
| mất 1%, 32 MiB | 7,1 · 5,9 · 7,1 (+ 5,5 ở lượt chính) | 25,3 · 23,6 · 11,5 (+ 14,1) |
| mất 0,1%, 128 MiB | 19,4 · 38,3 · 175,7 (+ 119) | 61,3 · 36,2 · 56,6 (+ 38) |

* **Mất 1%:** WT nhanh hơn WS **2–4 lần** ở cả 4 lần đo. Lý thuyết QUIC chịu mất gói tốt hơn được xác nhận.
* **Mất 0,1%:** dao động rất lớn (WS 19–176), **chưa kết luận được**. Cần chạy lâu hơn, nhiều lần hơn và trên mạng thật.
* Ở mạng mất gói, CPU / GB tăng mạnh (5–24 s) vì tốc độ thấp và chi phí cố định chiếm phần lớn; CPU tuyệt đối vẫn thấp.

### Người nhận chậm (3 người nhận, 1 người đọc 20 Mbit/s)
| | Người chậm | Trung bình | Chunk bị bỏ qua |
| :--- | ---: | ---: | ---: |
| WS | 20,8 Mbit/s | 568 Mbit/s | 234 / 256 |
| WT | 21,4 Mbit/s | 516 Mbit/s | 241 / 256 |

Người chậm không kéo hai người còn lại xuống; các chunk bị bỏ qua sẽ được bù bằng `RESUME_REQUEST`. Benchmark này cũng phát hiện quy tắc "tụt lại" cũ (chờ tối đa 2 s *mỗi lần*) không có tác dụng với người nhận chậm nhưng vẫn rút dữ liệu đều đặn. Quy tắc đã đổi sang tính *tổng* thời gian giữ chân, xem [04-transfer-and-resume](../../design/04-transfer-and-resume.md#backpressure--người-nhận-chậm).

Một vài chunk bị bỏ qua ở WT 1→5 (mạng sạch) và ở các bài mạng mất gói là đúng chính sách: một người nhận tạm thời chậm hơn những người khác. Ở WT 1→5 mạng sạch, nguyên nhân là client hết CPU.

## Kết luận cho ADR-0002 (chốt ở 0.6)
1. **CPU:** WT tốn khoảng gấp 2 lần WS trên mỗi GB, nhưng ở tải dự kiến cả hai đều dư CPU trên 1 OCPU. CPU **không** là lý do để loại WT.
2. **Mạng sạch:** WS nhanh hơn (khớp với đo trình duyệt ở [spike WT](../spikes/2026-12-17-webtransport.md)).
3. **Mạng mất gói nặng:** WT nhanh hơn rõ rệt. Đây là lợi thế thật cho người dùng 4G hoặc Wi-Fi yếu.
4. **Còn thiếu:** mạng di động thật (mất gói kiểu cụm, RTT dao động), số liệu đo bằng trình duyệt (CPU của trình duyệt mới là điểm nghẽn WT ở spike), và hệ số quy đổi M1 → A1.

→ Không nên bỏ WT. Hướng hợp lý: **giữ cả hai transport**, WS là đường mặc định an toàn (iOS WebKit có lỗi, mạng sạch nhanh hơn), WT bật khi trình duyệt hỗ trợ tốt và kết nối có dấu hiệu mất gói. Điều này cần đo trên điện thoại qua 4G trước khi chốt.

## Giới hạn của lần đo
* Client và relay cùng một VM: ở mạng sạch, client hết CPU trước.
* Mất gói của netem là ngẫu nhiên độc lập; mạng thật khác.
* Chưa có crypto thật ở client (AES-GCM và SHA-256 ở trình duyệt sẽ làm client chậm hơn, nhưng relay không đổi).
* Một máy, một ngày; chỉ nên so sánh tương đối.
