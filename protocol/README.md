# protocol/

Tài nguyên dùng chung giữa Rust (`crates/qqs-protocol`, `crates/qqs-crypto-wasm`) và TypeScript (`web/src/core/protocol`, `web/src/core/crypto`).

* `test-vectors/` — vector JSON: `{ "name", "hex", "decoded" }` cho frame; vector crypto trong `test-vectors/crypto/`.
* Đặc tả: [03-wire-protocol](../docs/design/03-wire-protocol.md), [crypto-spec](../docs/security/crypto-spec.md).
* Quy tắc thay đổi: [code-conventions §6](../docs/conventions/code-conventions.md#6-thay-đổi-protocol).
