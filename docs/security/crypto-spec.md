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
| *Tương lai (`mesh`)*: khóa danh tính | ECDH P-256 | Web Crypto |

## 2. Bí mật ghép đôi

| Cách vào | `mode` (`PAKE_MSG` đầu tiên của thành viên) | `password` cho PAKE |
| :--- | :--- | :--- |
| Mã chung — nhập tay | `0x01` | 6 chữ số PIN, mã hóa ASCII |
| Mã chung — link / QR | `0x02` | `room_secret` 16 byte (trong `#k=`) |
| Lời mời riêng — link / QR | `0x03` | `invite_secret` 16 byte của lời mời (trong `#k=`) |

* Host sinh: `room_secret = random(16)`; `PIN` = 6 chữ số ngẫu nhiên đều (rejection sampling, không dùng `% 10`); mỗi lời mời: `invite_id = base64url(random(6))`, `invite_secret = random(16)`.
* Host chọn password theo `mode` của thành viên; với `0x03`, dùng `invite_secret` của đúng `invite_id` mà relay báo trong `PEER_JOINED`. Mã chung bị tắt (`shared_code = false`) → từ chối `mode` `0x01` / `0x02`.
* PIN và mọi secret **không bao giờ** được gửi tới relay hoặc ghi log. Relay chỉ biết `invite_id`.

## 3. PAKE giữa host và từng thành viên

```text
idA = "qqs/v1/host"          idB = "qqs/v1/member"
context = "qqs/v1|" || room_code || "|" || u32_be(peer_id) || "|" || invite_id   (invite_id rỗng nếu dùng mã chung)
SPAKE2(password, idA, idB) → K_pake (32 B)
```

* Hiện thực: crate `spake2` 0.4 (RustCrypto), `Ed25519Group`; host là phía **A** (`start_a`), thành viên là phía **B** (`start_b`). Bản tin SPAKE2 dài **33 byte** (1 byte phía + điểm nén 32 byte).
* Sai mật khẩu **không** làm SPAKE2 báo lỗi: 2 bên chỉ ra `K_pake` khác nhau, và `KEY_CONFIRM` sẽ sai.

**Thứ tự bản tin (host cam kết trước, [ADR-0012](../adr/0012-host-commits-before-the-member-speaks.md)):**

| # | Hướng | Bản tin | Payload |
| ---: | :--- | :--- | :--- |
| 1 | M → H | `PAKE_MSG` (yêu cầu) | `mode` (1 B) |
| 2 | H → M | `PAKE_MSG` (cam kết) | `commit = SHA-256("qqs/v1/pake-commit" ‖ context ‖ spake2_host)` (32 B) |
| 3 | M → H | `PAKE_MSG` | `spake2_member` (33 B) |
| 4 | H → M | `PAKE_MSG`, `KEY_CONFIRM` | `spake2_host` (33 B); MAC của host |
| 5 | M → H | `KEY_CONFIRM` | MAC của thành viên |

* Thành viên kiểm tra `SHA-256("qqs/v1/pake-commit" ‖ context ‖ spake2_host) = commit` trước mọi việc khác; sai → `bad_message`, dừng ghép đôi.
* **Vì sao phải cam kết:** SAS chỉ có 24 bit. Ai đứng giữa (vd relay biết PIN bị lộ) làm 2 lượt ghép, một với host thật, một với thành viên thật, và cần 2 lượt ra cùng SAS. Không có cam kết, phía gửi sau trong một lượt có thể thử lại bản tin của mình (~2²⁴ lần SPAKE2, vài phút) cho tới khi SAS khớp lượt kia. Có cam kết: phía host cố định `spake2_host` trước khi thấy `spake2_member`, còn thành viên gửi `spake2_member` khi mới thấy `commit`. Không phía nào biết SAS trước khi bản tin của mình đã cố định, nên kẻ đứng giữa chỉ còn xác suất 2⁻²⁴ mỗi lượt thử, và mỗi lượt thử là một lần ghép đôi mà người thật nhìn thấy.
* `spake2_host` có ~252 bit ngẫu nhiên nên cam kết bằng hash là đủ che giấu, không cần nonce.

* Mỗi thành viên một phiên SPAKE2 độc lập (`peer_id` khác nhau → `context` khác nhau).
* Dẫn xuất (HKDF-SHA256, `salt = context`, `IKM = K_pake`):

| Khóa | `info` | Dài |
| :--- | :--- | :--- |
| `pair_key` | `"qqs/v1/pair-key"` | 32 B (AES-256-GCM) |
| `confirm_host` | `"qqs/v1/confirm/host"` | 32 B |
| `confirm_member` | `"qqs/v1/confirm/member"` | 32 B |
| `sas_seed` | `"qqs/v1/sas"` | 8 B |

* `transcript = SHA-256(context ‖ mode ‖ commit ‖ spake2_member ‖ spake2_host)`: 4 payload `PAKE_MSG` **đúng như đã gửi**, theo thứ tự gửi; `mode` và `commit` cũng được xác nhận.
* `KEY_CONFIRM` từ host = `HMAC(confirm_host, transcript)`; từ thành viên = `HMAC(confirm_member, transcript)`. So sánh hằng thời gian.
* Sai → host tăng bộ đếm thất bại, kick peer; đủ `max_pake_failures` → `LOCK_ROOM`. Lời mời riêng bị dùng sai PIN không áp dụng (secret 128-bit), nhưng `KEY_CONFIRM` sai với `mode = 0x03` → host **thu hồi lời mời** đó.
* Host quay lại sau khi mất kết nối thì tạo lượt ghép mới cho mọi người chưa được duyệt. Thành viên chưa nhận được `commit` thì gửi lại yêu cầu (bản trước có thể vẫn đang trên đường); host đã gửi `commit` rồi thì bỏ qua yêu cầu trùng. Đã nhận `commit` thì bắt đầu lượt mới.
* **Giới hạn đoán PIN phía host:** `KEY_CONFIRM` của host cho bên kia biết ngay PIN đúng hay sai, nên người đoán sai chỉ cần im lặng bỏ đi. Vì vậy mỗi lần host nhận một lượt ghép `mode = 0x01` (gửi `commit`) là tính 1 lần đoán, chỉ trả lại khi nhận `KEY_CONFIRM` đúng. Đủ **10** lần chưa được xác nhận → host không trả lời lượt ghép bằng PIN nào nữa (kể cả PIN đúng) cho tới khi có mã mới; link và lời mời riêng (secret 128-bit) vẫn dùng được. Xác suất đoán trúng tối đa 10⁻⁵ mỗi phòng. Con số này nằm ở client, không lấy từ relay, vì chính relay có thể là bên đoán.
* SAS: `n = u24_be(sas_seed[0..3])`; emoji thứ `i` (i = 0..3, trái sang phải) là `SAS[(n >> (18 − 6i)) & 63]`, với bảng dưới (dựa trên bảng SAS của Matrix — 64 emoji dễ phân biệt, có trên mọi nền tảng; đã kiểm tra hiển thị trên iOS 18 Safari, Android Firefox, macOS Chrome).

| | +0 | +1 | +2 | +3 | +4 | +5 | +6 | +7 |
| ---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| **0** | 🐶 | 🐱 | 🦁 | 🐎 | 🦄 | 🐷 | 🐘 | 🐰 |
| **8** | 🐼 | 🐓 | 🐧 | 🐢 | 🐟 | 🐙 | 🦋 | 🌷 |
| **16** | 🌳 | 🌵 | 🍄 | 🌏 | 🌙 | ☁️ | 🔥 | 🍌 |
| **24** | 🍎 | 🍓 | 🌽 | 🍕 | 🎂 | ❤️ | 😀 | 🤖 |
| **32** | 🎩 | 👓 | 🔧 | 🎅 | 👍 | ☂️ | ⌛ | ⏰ |
| **40** | 🎁 | 💡 | 📕 | ✏️ | 📎 | ✂️ | 🔒 | 🔑 |
| **48** | 🔨 | ☎️ | 🏁 | 🚂 | 🚲 | ✈️ | 🚀 | 🏆 |
| **56** | ⚽ | 🎸 | 🎺 | 🔔 | ⚓ | 🎧 | 📁 | 📌 |


## 4. Khóa file & bọc khóa

Áp dụng cho **mọi chủ file** (host hoặc thành viên gửi ngược). Ký hiệu `O` = `owner_peer`, `T` = đích.

* `file_key = random(32)`, sinh riêng cho mỗi file. Phía chủ file, `file_key` là `CryptoKey` **extractable** (cần để `wrapKey` cho đích accept muộn) nhưng **chỉ nằm trong bộ nhớ transfer worker**.
* Để chủ file resume sau reload, `file_key` được lưu vào IndexedDB **ở dạng đã bọc** bằng `storage_key` — một khóa AES-256-GCM non-extractable sinh lần đầu dùng app và lưu trong IndexedDB. Không bao giờ ghi bản rõ.
  ```text
  sealed_file_key = nonce (12, ngẫu nhiên) || AES-GCM(storage_key, file_key, AAD) [32 + 16]
  AAD = "qqs/v1/stored-file-key" || file_id
  ```
  Chỉ dùng trên chính thiết bị đó (không đi qua mạng) nên không có test vector; AAD gắn `file_id` để bản bọc của file này không mở được thành khóa của file khác.
* **Khóa cặp O–T** (`pair_key_OT`): trong `host_only` / `host_and_members`, luôn là `pair_key` giữa host và thành viên. Trong `mesh` (tương lai), giữa 2 thành viên là `member_key` (§8).
* `KEY_WRAP` payload:
  ```text
  file_id (16) || wrap_alg (1) || nonce (12, ngẫu nhiên) || AES-GCM(wrap_key, file_key, AAD) [32 + 16]
  wrap_alg = 0x01 → wrap_key = pair_key       (MVP)
             0x02 → wrap_key = member_key     (tương lai, mesh)
  AAD = "qqs/v1/key-wrap" || file_id || u32_be(O) || u32_be(T)
  ```
  Bên nhận gặp `wrap_alg` không hỗ trợ → `FILE_REJECT(reason = "unsupported")`.
* `MANIFEST` payload: `nonce (12, ngẫu nhiên) || AES-GCM(pair_key_OT, JSON, AAD = "qqs/v1/manifest" || u32_be(O) || u32_be(T))`.
* AAD gắn chiều gửi (O → T) nên relay không thể đem `KEY_WRAP` / `MANIFEST` của chiều này phát lại cho chiều khác.

## 5. Mã hóa chunk

```text
nonce = 0x00000000 || u64_be(chunk_index)
AAD   = version || msg_type || file_id || u32_be(chunk_index) || u32_be(total_chunks)
ct||tag = AES-256-GCM(file_key, nonce, chunk_plaintext, AAD)
```

* Nonce tất định là an toàn vì: mỗi `file_key` chỉ dùng cho 1 file; mỗi `chunk_index` ứng với đúng 1 plaintext; gửi lại tạo ciphertext **giống hệt**.
* Bắt buộc: không bao giờ mã hóa 2 plaintext khác nhau với cùng (`file_key`, `chunk_index`). `name`, `size`, `last_modified` giống nhau **không** chứng minh file chọn lại sau reload có cùng nội dung, nên chủ file làm như sau:
  * Trước khi mã hóa chunk `i` lần đầu, lưu `SHA-256(chunk_plaintext)` vào IndexedDB `chunk_hashes` (khóa `[file_id, i]`), và chỉ gửi sau khi đã ghi xong. Nhờ vậy reload ở bất kỳ lúc nào cũng không làm mất hash của một chunk đã gửi.
  * Mỗi lần đọc lại chunk `i` (gửi lại, resume, chọn lại file), hash phải khớp hash đã lưu. Không khớp thì **dừng file**: không mã hóa, gửi `CANCEL(unreadable)`. Chunk chưa từng được mã hóa thì không có gì để so.
  * Khi chọn lại file, chunk 0 được kiểm tra ngay, nên chọn nhầm file bị từ chối tức thì.
  * Hash bị xóa cùng bản ghi `transfers` của file.
* Giới hạn: `total_chunks < 2³²`; với chunk 1 MiB và file ≤ 2 GiB → ≤ 2048 chunk, rất xa giới hạn an toàn của AES-GCM.
* `FILE_DONE` payload: `file_id (16) || AES-GCM(file_key, nonce = 0xFFFFFFFF || 0x00000000_00000000, sha256, AAD = "qqs/v1/file-done" || file_id)` (nonce dành riêng, không trùng nonce chunk).

## 6. Lưu khóa phía client

| Khóa | Nơi | Thuộc tính |
| :--- | :--- | :--- |
| `pair_key[*]` | IndexedDB `sessions` | `CryptoKey`, non-extractable, usages `encrypt/decrypt/wrapKey/unwrapKey` |
| `file_key` (khi là đích) | IndexedDB `transfers`, xóa ngay khi file được xác minh (chunk đã lưu ở dạng giải mã) | `unwrapKey` → non-extractable, `decrypt` |
| `file_key` (khi là chủ file) | Bộ nhớ worker; IndexedDB chỉ lưu bản bọc bằng `storage_key` | không ghi bản rõ |
| `storage_key` | IndexedDB `sessions` | `CryptoKey`, non-extractable, usages `wrapKey/unwrapKey` |
| PIN / `room_secret` / `invite_secret` (host) | Chỉ bộ nhớ, xóa khi phòng đóng hoặc lời mời đã dùng | — |
| *Tương lai*: khóa danh tính | IndexedDB `sessions` | ECDH P-256, private key non-extractable |

Xóa toàn bộ khóa của phòng khi: phòng đóng, người dùng bấm "Hủy", hoặc quá 24 h.

## 7. Test vectors bắt buộc

`protocol/test-vectors/crypto/` (sinh bằng `uv run scripts/gen-crypto-vectors.py`, độc lập với Rust/TS — AES-GCM lấy từ OpenSSL qua gói `cryptography`; không sửa tay):

* `pairing.json` — `context`, khóa HKDF, transcript, `KEY_CONFIRM` (3 `mode`), SAS. Rust (`qqs-crypto-wasm`) và TS (`web/src/core/crypto`) cùng chạy.
* `file.json` — `KEY_WRAP` (`wrap_alg = 0x01`, chiều host → thành viên và thành viên → host), `MANIFEST` (2 chiều), chunk (nonce / AAD / ciphertext, gồm chunk cuối ngắn, `chunk_index` lớn, file rỗng), `FILE_DONE`. Chỉ TS chạy: relay không bao giờ giải mã, nên phía Rust không có code mã hóa file.

Test TS còn kiểm: đảo chiều O → T, đổi `chunk_index` / `total_chunks`, sửa 1 bit đều làm giải mã thất bại; `wrap_alg` lạ → `unsupported_wrap_alg`.

## 8. Tương lai: khóa danh tính cho `mesh`

> **Chưa triển khai trong MVP.** Định nghĩa sẵn để bật `mesh` mà không đổi wire format ([ADR-0007](../adr/0007-mesh-ready-room-with-phased-send-policy.md)).

Host đóng vai **người giới thiệu tin cậy**: thành viên không cần ghép đôi với nhau.

1. Khi được duyệt, mỗi thành viên M sinh khóa danh tính `id_M` (ECDH P-256, private non-extractable) và gửi `IDENTITY_KEY = AES-GCM(pair_key_M, pub(id_M), AAD = "qqs/v1/identity" || u32_be(M))` cho host.
2. Host duy trì `ROSTER = { version, members: [{ peer_id, display_name, identity_pub }] }` (`display_name` = tên lời mời nếu có) và gửi cho từng thành viên, mã hóa bằng `pair_key` của thành viên đó (AAD = `"qqs/v1/roster" || u32_be(version)`). Gửi lại mỗi khi có người được duyệt / kick / rời; thành viên bỏ qua `version` cũ hơn bản đang có.
3. Khóa giữa 2 thành viên A, B:
   ```text
   shared     = ECDH(priv(id_A), pub(id_B))
   member_key = HKDF-SHA256(IKM = shared,
                            salt = "qqs/v1|" || room_code,
                            info = "qqs/v1/member-key" || u32_be(min(A,B)) || u32_be(max(A,B)))
   ```
   Dùng cho `MANIFEST` và `KEY_WRAP` (`wrap_alg = 0x02`) giữa A và B. SAS tùy chọn giữa 2 thành viên: HKDF cùng IKM, `info = "qqs/v1/member-sas"`.
4. Tin cậy: thành viên tin khóa của nhau **vì host đã duyệt và xác nhận** trong `ROSTER` (E2EE với từng thành viên → relay không sửa được). Host là chủ phòng nên giả định tin cậy này chấp nhận được; rủi ro được ghi ở [threat-model](threat-model.md) (TH-19).
