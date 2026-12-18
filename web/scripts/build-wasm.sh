#!/usr/bin/env bash
# Builds crates/qqs-crypto-wasm (SPAKE2) into src/core/crypto/wasm/.
# The output is generated, so it is git-ignored; run `pnpm wasm` after a clone
# and whenever the crate changes. Needs the wasm32 target and wasm-bindgen-cli
# at the version pinned in Cargo.lock.
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
out="$root/web/src/core/crypto/wasm"

cargo build --quiet --release -p qqs-crypto-wasm --target wasm32-unknown-unknown \
  --manifest-path "$root/Cargo.toml"
wasm-bindgen --target web --out-dir "$out" \
  "$root/target/wasm32-unknown-unknown/release/qqs_crypto_wasm.wasm"
