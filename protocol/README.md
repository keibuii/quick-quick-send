# protocol/

Resources shared by Rust (`crates/qqs-protocol`, `crates/qqs-crypto-wasm`) and TypeScript (`web/src/core/protocol`, `web/src/core/crypto`).

* `test-vectors/frames.json` — frame vectors (format: [03-wire-protocol § Test vectors](../docs/design/03-wire-protocol.md#test-vectors)). Regenerate with `python3 scripts/gen-frame-vectors.py`; never edit by hand.
* `test-vectors/crypto/` — pairing and key-schedule vectors. Regenerate with `python3 scripts/gen-crypto-vectors.py`.
* Specs: [03-wire-protocol](../docs/design/03-wire-protocol.md), [crypto-spec](../docs/security/crypto-spec.md).
* Change rules: [code-conventions §6](../docs/conventions/code-conventions.md#6-thay-đổi-protocol).
