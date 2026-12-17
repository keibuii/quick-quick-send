# protocol/

Tài nguyên dùng chung giữa Rust (`crates/qqs-protocol`, `crates/qqs-crypto-wasm`) và TypeScript (`web/src/core/protocol`, `web/src/core/crypto`).

* `test-vectors/frames.json` — vector frame (định dạng: [03-wire-protocol § Test vectors](../docs/design/03-wire-protocol.md#test-vectors)); sinh lại bằng `python3 scripts/gen-frame-vectors.py`, không sửa tay.
* `test-vectors/crypto/` — vector crypto (Giai đoạn 0.4).
* Đặc tả: [03-wire-protocol](../docs/design/03-wire-protocol.md), [crypto-spec](../docs/security/crypto-spec.md).
* Quy tắc thay đổi: [code-conventions §6](../docs/conventions/code-conventions.md#6-thay-đổi-protocol).
