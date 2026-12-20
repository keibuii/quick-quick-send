//! Simulated QuickQuickSend clients over the real relay path: one owner sends a
//! file to N receivers (HELLO → JOIN_ROOM → FILE_ANNOUNCE → KEY_WRAP →
//! DATA_CHUNK… → FILE_DONE → RESUME_REQUEST… → FILE_VERIFIED). Payloads are
//! filler shaped like sealed chunks; no real crypto runs.
//!
//! Used by the `qqs-loadtest` binary (benchmarks) and by the relay's
//! integration tests.
#![forbid(unsafe_code)]

pub mod api;
pub mod client;
pub mod host;
pub mod payload;
pub mod peer;
pub mod receiver;
