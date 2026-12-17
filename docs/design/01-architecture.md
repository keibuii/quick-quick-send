# 01 — Kiến trúc tổng thể

> Trạng thái: **Draft v0.1** · Nguồn: [master-plan](../plan/master-plan.md) · Liên quan: [ADR](../adr/README.md)

## 1. Mục tiêu

**QuicQuicSend** là PWA cho phép **1 người gửi truyền ảnh, video, file cho nhiều người nhận** ở bất kỳ mạng / nền tảng nào, **giữ nguyên từng byte** của file gốc, **mã hóa đầu-cuối**, qua một **Rust Relay Server** dùng **WebTransport (HTTP/3 + QUIC)** làm luồng chính và **WebSocket** làm fallback.

### Phạm vi MVP
* 1 host → tối đa 5 người nhận / phòng; accept / reject từng file.
* Người vào muộn, mạng chậm, rớt mạng vẫn nhận đủ file (bù chunk thiếu).
* Giới hạn dung lượng, quota theo IP, ngân sách egress theo ngày / tháng.
* Chạy trên 1 relay: Oracle Cloud A1 — 1 OCPU / 6 GB.

### Ngoài phạm vi MVP
* P2P trực tiếp (WebRTC DataChannel), nhiều người gửi / phòng, tài khoản & gói trả phí, nhiều relay.

## 2. Sơ đồ ngữ cảnh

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
|                     QUICQUICSEND RELAY SERVER (Rust / tokio)                      |
|  WebTransport (443/UDP) | WebSocket (443/TCP) | REST / healthcheck / metrics      |
|  Room Registry · QuotaManager · BudgetManager                                     |
|  Room Actor (1 task / phòng): peers, subscriptions, fan-out, hàng đợi theo byte   |
+-----------------------------------------------------------------------------------+
```

## 3. Thành phần

| Thành phần | Công nghệ | Trách nhiệm | Tài liệu |
| :--- | :--- | :--- | :--- |
| Web client (PWA) | Vite + React + TS, Web Worker, WASM | UI, đọc / ghi file, mã hóa, hash, transport | [06-web-client](06-web-client.md) |
| Relay server | Rust, tokio, wtransport, axum | Phòng, định tuyến, fan-out, backpressure, quota | [05-relay-server](05-relay-server.md) |
| Wire protocol & API | Framing nhị phân 12 byte, REST `/api/v1` | Hợp đồng giữa client và relay | [03-wire-protocol](03-wire-protocol.md), [09-api-and-data-flow](09-api-and-data-flow.md) |
| Crypto | SPAKE2 (WASM), HKDF, AES-256-GCM | Ghép đôi, E2EE | [crypto-spec](../security/crypto-spec.md) |
| Hạ tầng | Oracle A1, Let's Encrypt | Chạy relay, TLS, giám sát | [08-deployment](08-deployment.md) |

## 4. Nguyên tắc kiến trúc

1. **Giữ nguyên byte:** không nén, không re-encode. Toàn vẹn = AES-GCM tag từng chunk + SHA-256 toàn file.
2. **Upload một lần, relay fan-out:** băng thông upload của host không tăng theo số người nhận.
3. **Người chậm không kéo cả phòng:** hàng đợi riêng từng người nhận; người tụt lại tự bù chunk sau.
4. **WebTransport mặc định, WebSocket fallback:** thử song song, ghi nhớ lựa chọn; hai bên có thể khác transport.
5. **Relay không phải bên tin cậy:** relay không đọc được nội dung, tên file, hash ([threat-model](../security/threat-model.md)).
6. **Relay không có trạng thái file:** resume nằm ở client (OPFS + IndexedDB); relay chỉ giữ phòng, subscription, bộ đếm.
7. **Tài nguyên server có ngân sách:** mọi tài nguyên (RAM, băng thông, egress tháng) đều có giới hạn cấu hình được ([07-limits-and-quota](07-limits-and-quota.md)).

## 5. Relay biết gì / không biết gì

| Relay biết | Relay không biết |
| :--- | :--- |
| IP, `device_name`, số người nhận, thời điểm | Tên file, MIME, `last_modified` |
| `file_id`, kích thước, số chunk (để kiểm tra giới hạn) | Nội dung file |
| Ai accept / reject file nào, tiến độ (ACK) | SHA-256 của file |
| Lưu lượng vào / ra | PIN / secret QR, mọi khóa |

## 6. Tech stack

* **Frontend:** Vite, React, TypeScript (strict), `vite-plugin-pwa`, `hash-wasm`, Web Crypto, OPFS, IndexedDB, Wake Lock.
* **Relay:** Rust (edition 2024), `tokio`, `wtransport`, `axum`, `serde`, `bytes`, `tracing`, `governor`, `dashmap`, `config`.
* **Dùng chung:** `crates/qqs-crypto-wasm` (SPAKE2 → WASM), `protocol/test-vectors` (vector dùng chung Rust & TS).

## 7. Quyết định kiến trúc chính

Xem [ADR](../adr/README.md): relay thay vì P2P (0001), WT + WS fallback (0002), PAKE (0003), fan-out với `file_key` (0004), mô hình actor (0005), ngân sách egress (0006).
