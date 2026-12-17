# Spike 0.3 — WebTransport trên trình duyệt / thiết bị thật

Nhánh `spike/wtransport-browsers`, **không merge**. Kết quả ghi ở `docs/plan/spikes/`.

```bash
cd spikes/wt-echo
cargo run --release              # tự dò IP LAN; hoặc: cargo run --release -- 192.168.1.10
```

* Mac: mở `http://localhost:8080/` (localhost là secure context).
* Điện thoại cùng Wi-Fi: mở `https://<IP LAN>:8443/`, chấp nhận cảnh báo chứng chỉ, bấm **Chạy thử**.
* Mỗi lần chạy, trang gửi kết quả về server: in dòng `REPORT ...` và ghi thêm vào `results.jsonl` (không ghi IP).

Cổng: UDP 4433 (WebTransport, cert tự ký ECDSA 13 ngày → `serverCertificateHashes`), TCP 8443 (HTTPS + `wss`), TCP 8080 (HTTP, chỉ localhost).

Bài thử dùng frame `qqs-protocol` thật: 10 × `PING`/`PONG` (RTT trung vị); `FILE_ANNOUNCE` + 32 × `DATA_CHUNK` 1 MiB tải lên (uni stream / WS) → `FILE_VERIFIED`; `RESUME_REQUEST` → 32 chunk tải xuống.
