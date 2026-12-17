# Đặc tả Mật mã (Crypto Spec)

> Trạng thái: **Draft v0.1** — mọi thay đổi phải được review bởi ít nhất 1 người khác và cập nhật test vectors. Không tự "sáng tạo" primitive: chỉ dùng các thư viện được liệt kê.

## 1. Primitive & thư viện

| Mục đích | Thuật toán | Thư viện |
| :--- | :--- | :--- |
| PAKE | SPAKE2 trên Ed25519 | Rust crate `spake2` → WASM (`crates/qqs-crypto-wasm`) |
| Dẫn xuất khóa | HKDF-SHA256 | Web Crypto |
| Xác nhận khóa | HMAC-SHA256 | Web Crypto |
| Mã hóa | AES-256-GCM (nonce 96-bit, tag 128-bit) | Web Crypto |
| Hash toàn file | SHA-256 streaming | `hash-wasm` |
| Số ngẫu nhiên | CSPRNG | `crypto.getRandomValues` (client), `rand::rngs::OsRng` (relay) |

## 2. Bí mật ghép đôi

| Cách vào | `password` cho PAKE |
| :--- | :--- |
| Quét QR / mở link | 16 byte secret trong `#k=` (base64url) |
| Nhập tay | 6 chữ số PIN, mã hóa ASCII |

* Host sinh: `room_secret = random(16)`; `PIN` = 6 chữ số ngẫu nhiên đều (rejection sampling, không dùng `% 10`). Host chấp nhận **cả hai** password cho phòng (chạy PAKE với password tương ứng mà người nhận khai báo bằng byte đầu của `PAKE_MSG` đầu tiên: `0x01` = PIN, `0x02` = QR — xem [09-api-and-data-flow](../design/09-api-and-data-flow.md#52-bản-tin-nhị-phân-cờ-encrypted--1-trừ-pake_msg-key_confirm)).
* PIN và secret **không bao giờ** được gửi tới relay hoặc ghi log.

## 3. PAKE với từng người nhận

```text
idA = "qqs/v1/host"          idB = "qqs/v1/receiver"
context = "qqs/v1|" || room_code || "|" || peer_id_u32_be
SPAKE2(password, idA, idB) → K_pake (32 B)
```

* Mỗi người nhận một phiên SPAKE2 độc lập (peer_id khác nhau → context khác nhau).
* Dẫn xuất (HKDF-SHA256, `salt = context`, `IKM = K_pake`):

| Khóa | `info` | Dài |
| :--- | :--- | :--- |
| `pair_key` | `"qqs/v1/pair-key"` | 32 B (AES-256-GCM) |
| `confirm_host` | `"qqs/v1/confirm/host"` | 32 B |
| `confirm_recv` | `"qqs/v1/confirm/receiver"` | 32 B |
| `sas_seed` | `"qqs/v1/sas"` | 8 B |

* `transcript = SHA-256(context || pake_msg_host || pake_msg_receiver)`.
* `KEY_CONFIRM` từ host = `HMAC(confirm_host, transcript)`; từ người nhận = `HMAC(confirm_recv, transcript)`. So sánh hằng thời gian.
* Sai → host tăng bộ đếm thất bại, kick peer; đủ `max_pake_failures` → `LOCK_ROOM`.
* SAS: 4 emoji chọn từ bảng 64 emoji cố định bằng 24 bit đầu của `sas_seed`.

## 4. Khóa file & bọc khóa

* `file_key = random(32)`, sinh riêng cho mỗi file. Phía host, `file_key` là `CryptoKey` **extractable** (cần để `wrapKey` cho người accept muộn) nhưng **chỉ nằm trong bộ nhớ transfer worker**.
* Để host resume sau reload, `file_key` được lưu vào IndexedDB **ở dạng đã bọc** bằng `storage_key` — một khóa AES-256-GCM non-extractable sinh lúc tạo phòng và lưu trong IndexedDB. Không bao giờ ghi bản rõ.
* `KEY_WRAP` payload: `file_id (16) || nonce (12, ngẫu nhiên) || AES-GCM(pair_key[X], file_key, AAD = "qqs/v1/key-wrap" || file_id || peer_id_u32_be)`.
* `MANIFEST` payload: `nonce (12, ngẫu nhiên) || AES-GCM(pair_key[X], JSON, AAD = "qqs/v1/manifest" || peer_id_u32_be)`.

## 5. Mã hóa chunk

```text
nonce = 0x00000000 || u64_be(chunk_index)
AAD   = version || msg_type || file_id || u32_be(chunk_index) || u32_be(total_chunks)
ct||tag = AES-256-GCM(file_key, nonce, chunk_plaintext, AAD)
```

* Nonce tất định là an toàn vì: mỗi `file_key` chỉ dùng cho 1 file; mỗi `chunk_index` ứng với đúng 1 plaintext; gửi lại tạo ciphertext **giống hệt**.
* Bắt buộc: không bao giờ mã hóa 2 plaintext khác nhau với cùng (`file_key`, `chunk_index`) — host phải xác minh file chọn lại khi resume (`name`, `size`, `last_modified`) và **sinh `file_key` mới** nếu nghi ngờ file đã thay đổi.
* Giới hạn: `total_chunks < 2³²`; với chunk 1 MiB và file ≤ 2 GiB → ≤ 2048 chunk, rất xa giới hạn an toàn của AES-GCM.
* `FILE_DONE` payload: `file_id (16) || AES-GCM(file_key, nonce = 0xFFFFFFFF || 0x00000000_00000000, sha256, AAD = "qqs/v1/file-done" || file_id)` (nonce dành riêng, không trùng nonce chunk).

## 6. Lưu khóa phía client

| Khóa | Nơi | Thuộc tính |
| :--- | :--- | :--- |
| `pair_key[*]` | IndexedDB `sessions` | `CryptoKey`, non-extractable, usages `encrypt/decrypt/wrapKey/unwrapKey` |
| `file_key` (người nhận) | IndexedDB `transfers` | `unwrapKey` → non-extractable, `decrypt` |
| `file_key` (host) | Bộ nhớ worker; IndexedDB chỉ lưu bản bọc bằng `storage_key` | không ghi bản rõ |
| `storage_key` (host) | IndexedDB `sessions` | `CryptoKey`, non-extractable, usages `wrapKey/unwrapKey` |
| PIN / secret | Chỉ bộ nhớ, xóa khi phòng đóng | — |

Xóa toàn bộ khóa khi: phòng đóng, người dùng bấm "Hủy", hoặc quá 24 h.

## 7. Test vectors bắt buộc

`protocol/test-vectors/crypto/`: HKDF labels, `KEY_CONFIRM`, `KEY_WRAP`, `MANIFEST`, chunk (nonce / AAD / ciphertext), `FILE_DONE`, SAS. Cả Rust (`qqs-crypto-wasm`, `qqs-loadtest`) và TS chạy chung.
