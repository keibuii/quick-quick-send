# Spike 0.4 — PAKE bằng WASM & picker ảnh (2026-12-17)

Mục tiêu ([roadmap 0.4](../roadmap.md#giai-đoạn-0--đặc-tả-spike--benchmark-57-ngày)): SPAKE2 chạy được trong trình duyệt di động, 2 bên ra cùng khóa và cùng SAS; xem picker ảnh trên iOS / Android có sửa file không.

Code: crate `crates/qqs-crypto-wasm` (trên `main`); trang thử `spikes/pake-wasm/` nằm trên nhánh `spike/pake-wasm` (không merge), nay đã xóa vì nó theo luồng ghép đôi trước [ADR-0012](../../adr/0012-host-commits-before-the-member-speaks.md). Trang chạy cả 2 phía ghép đôi trong cùng một trang và tự gửi kết quả về máy Mac (không gửi tên file, không ghi IP).

## Cách làm
* `spake2` 0.4 (RustCrypto, Ed25519) → `wasm32-unknown-unknown` → `wasm-bindgen --target web`. Chỉ export lớp `Pake` (`new(role, password)`, `message`, `finish`); HKDF / HMAC / SHA-256 / SAS làm bằng Web Crypto, đúng [crypto-spec §1](../../security/crypto-spec.md#1-primitive--thư-viện).
* Vector dùng chung `protocol/test-vectors/crypto/pairing.json` sinh bằng Python (HKDF tự viết, đã kiểm với RFC 5869 test case 1). Rust (`cargo test -p qqs-crypto-wasm`) và Web Crypto trên từng máy đều phải khớp.
* Trang cần secure context (Web Crypto) → HTTPS cert tự ký trên LAN. Lưu ý: `openssl` của macOS (LibreSSL) mặc định ghi tham số đường cong EC dạng tường minh, trình duyệt từ chối khi bắt tay TLS → phải thêm `-pkeyopt ec_param_enc:named_curve`.

## Kết quả PAKE
| Thiết bị | Mọi kiểm tra | SPAKE2 mỗi bên | 64 emoji |
| :--- | :--- | ---: | :--- |
| macOS Chrome 159 | ✓ | 0,4–0,6 ms | hiển thị đủ |
| iOS 18.7 Safari 27.3 | ✓ | 0,68–0,78 ms | hiển thị đủ |
| Android 17 Firefox 162 | ✓ | 0,68–0,75 ms | hiển thị đủ |
| Android Chrome 159 | ✓ | 0,75 ms | hiển thị đủ |

Kiểm tra gồm: đúng PIN → cùng `K_pake`; sai PIN → khác; Web Crypto khớp 3 vector (`mode` 0x01/0x02/0x03); `KEY_CONFIRM` khớp; SAS 2 bên giống nhau. WASM: **107 KB (37 KB gzip)**, tải ~12 ms trên Mac.

Đã chốt trong crypto-spec §3: bảng 64 emoji SAS, thứ tự bit, payload `PAKE_MSG` (thành viên có byte `mode` đứng trước) và transcript dùng payload đúng như đã gửi.

## Kết quả picker ảnh
Cùng một ảnh mới chụp, đã xác nhận có vị trí trong app Ảnh / Google Photos, chọn bằng 2 cách:

| Thiết bị | Cách chọn | Nhận được | GPS |
| :--- | :--- | :--- | :--- |
| iPhone (camera "Hiệu suất cao") | `<input accept="image/*">` → Thư viện ảnh | **JPEG** 2,78 MB (đã chuyển đổi) | còn toạ độ |
| iPhone | `<input>` → Tệp (sau "Lưu vào Tệp") | **HEIC** 1,53 MB | còn toạ độ |
| Android Firefox | Thư viện (Gallery) | JPEG 4,44 MB | **toạ độ bị ghi đè về 0** |
| Android Firefox | Files | **cùng hash** với dòng trên | **toạ độ bị ghi đè về 0** |
| Android Chrome | Thư viện (Gallery) và Files | **cùng hash** với 2 dòng trên (cùng ảnh) | **toạ độ bị ghi đè về 0** |

Lượt đo đầu (cách làm chưa rõ ràng) còn cho thấy trên Android, cùng một ảnh qua 2 app khác nhau trong hộp chọn có thể ra 2 file cùng kích thước nhưng khác hash: một bản còn toạ độ, một bản bị xoá. Tức là kết quả phụ thuộc app nguồn và quyền của nó.

**Kết luận:**
* Không thể hứa "ảnh nguyên bản" tuyệt đối: hệ điều hành có thể sửa file **trước khi** trình duyệt đọc được. App cam kết giữ nguyên **từng byte của file trình duyệt nhận được**, kiểm bằng SHA-256 đầu-cuối.
* iPhone: chọn qua **Tệp** là đường giữ được HEIC gốc. UI cần gợi ý điều này.
* Android (Chrome và Firefox như nhau): web app không lấy được GPS trong ảnh (không xin được `ACCESS_MEDIA_LOCATION`). Ghi rõ trong trợ giúp.
* Đã cập nhật [06-web-client — Lưu ý nền tảng](../../design/06-web-client.md#lưu-ý-nền-tảng-rủi-ro-với-mục-tiêu-nguyên-bản).

## Còn mở
* Chưa đo HEIC qua thư viện ảnh khi người dùng chọn "Tuỳ chọn → Tất cả dữ liệu ảnh" (nếu iOS có tuỳ chọn này cho web).
* `opt-level = "z"` + `wasm-opt` có thể giảm WASM thêm; chưa cần.
