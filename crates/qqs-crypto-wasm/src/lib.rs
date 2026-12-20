//! Pairing crypto for QuickQuickSend (docs/security/crypto-spec.md §3).
//!
//! * [`pake`]: SPAKE2 over Ed25519 (`spake2` crate), exported to the browser
//!   through WebAssembly. This is the only primitive Web Crypto lacks.
//! * [`schedule`]: the key schedule after SPAKE2 (HKDF, transcript,
//!   `KEY_CONFIRM`, SAS). Browsers do this with Web Crypto; the Rust version
//!   exists for the shared test vectors and for `qqs-loadtest`.
#![forbid(unsafe_code)]

pub mod pake;
pub mod schedule;

#[cfg(target_arch = "wasm32")]
mod wasm;
