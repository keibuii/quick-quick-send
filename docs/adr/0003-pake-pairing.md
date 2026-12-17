# ADR-0003: Ghép đôi bằng PAKE (SPAKE2) với PIN / secret không đi qua relay

* **Trạng thái:** Accepted
* **Ngày:** 2026-12-17

## Bối cảnh

ECDH thuần với khóa công khai trao đổi qua relay cho phép relay làm MITM. Mã 6 số quá yếu để làm khóa trực tiếp.

## Quyết định

Mã ghép đôi = `room_code` (server biết) + PIN 6 số (server không biết); QR mang secret 128-bit trong `#fragment`. Dùng **SPAKE2** (crate `spake2` → WASM) + `KEY_CONFIRM`; host duyệt từng thiết bị; 3 lần sai → khóa phòng.

## Hệ quả

* + Relay không MITM được; kẻ tấn công chỉ có 1 lần đoán online.
* - Mã dài hơn (10 chữ số); cần thư viện WASM cho PAKE.
