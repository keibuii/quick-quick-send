//! Key schedule after SPAKE2 (crypto-spec §3).

use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

/// SAS table (crypto-spec §3, SAS table), indexed 0–63.
pub const SAS_EMOJI: [&str; 64] = [
    "🐶", "🐱", "🦁", "🐎", "🦄", "🐷", "🐘", "🐰", "🐼", "🐓", "🐧", "🐢", "🐟", "🐙", "🦋", "🌷",
    "🌳", "🌵", "🍄", "🌏", "🌙", "☁️", "🔥", "🍌", "🍎", "🍓", "🌽", "🍕", "🎂", "❤️", "😀", "🤖",
    "🎩", "👓", "🔧", "🎅", "👍", "☂️", "⌛", "⏰", "🎁", "💡", "📕", "✏️", "📎", "✂️", "🔒", "🔑",
    "🔨", "☎️", "🏁", "🚂", "🚲", "✈️", "🚀", "🏆", "⚽", "🎸", "🎺", "🔔", "⚓", "🎧", "📁", "📌",
];

/// Keys derived from `K_pake` for one host–member pair.
#[derive(Clone, PartialEq, Eq)]
pub struct PairKeys {
    pub pair_key: [u8; 32],
    pub confirm_host: [u8; 32],
    pub confirm_member: [u8; 32],
    pub sas_seed: [u8; 8],
}

impl std::fmt::Debug for PairKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PairKeys { .. }")
    }
}

/// `"qqs/v1|" || room_code || "|" || u32_be(peer_id) || "|" || invite_id`.
#[must_use]
pub fn context(room_code: &str, peer_id: u32, invite_id: &str) -> Vec<u8> {
    let mut c = Vec::with_capacity(16 + room_code.len() + invite_id.len());
    c.extend_from_slice(b"qqs/v1|");
    c.extend_from_slice(room_code.as_bytes());
    c.push(b'|');
    c.extend_from_slice(&peer_id.to_be_bytes());
    c.push(b'|');
    c.extend_from_slice(invite_id.as_bytes());
    c
}

/// HKDF-SHA256 with `salt = context`, `IKM = K_pake`.
#[must_use]
pub fn derive(k_pake: &[u8; 32], context: &[u8]) -> PairKeys {
    let hk = Hkdf::<Sha256>::new(Some(context), k_pake);
    let mut keys = PairKeys {
        pair_key: [0; 32],
        confirm_host: [0; 32],
        confirm_member: [0; 32],
        sas_seed: [0; 8],
    };
    // Output lengths are far below HKDF's 255 * 32 limit, so expand cannot fail.
    for (info, out) in [
        (&b"qqs/v1/pair-key"[..], &mut keys.pair_key[..]),
        (b"qqs/v1/confirm/host", &mut keys.confirm_host[..]),
        (b"qqs/v1/confirm/member", &mut keys.confirm_member[..]),
        (b"qqs/v1/sas", &mut keys.sas_seed[..]),
    ] {
        let _ = hk.expand(info, out);
    }
    keys
}

/// The host's `PAKE_MSG` before it sees the member's SPAKE2 message:
/// `SHA-256("qqs/v1/pake-commit" || context || spake2_host)` (ADR-0012).
#[must_use]
pub fn commitment(context: &[u8], spake2_host: &[u8]) -> [u8; 32] {
    Sha256::new()
        .chain_update(b"qqs/v1/pake-commit")
        .chain_update(context)
        .chain_update(spake2_host)
        .finalize()
        .into()
}

/// The four `PAKE_MSG` payloads, exactly as sent and in that order.
#[derive(Debug, Clone, Copy)]
pub struct PakeMessages<'a> {
    pub mode: u8,
    pub commit: &'a [u8; 32],
    pub spake2_member: &'a [u8],
    pub spake2_host: &'a [u8],
}

/// `SHA-256(context || mode || commit || spake2_member || spake2_host)`.
#[must_use]
pub fn transcript(context: &[u8], messages: PakeMessages<'_>) -> [u8; 32] {
    Sha256::new()
        .chain_update(context)
        .chain_update([messages.mode])
        .chain_update(messages.commit)
        .chain_update(messages.spake2_member)
        .chain_update(messages.spake2_host)
        .finalize()
        .into()
}

fn mac(key: &[u8; 32]) -> Hmac<Sha256> {
    // HMAC accepts keys of any length.
    <Hmac<Sha256> as Mac>::new_from_slice(key).unwrap_or_else(|_| unreachable!())
}

/// `KEY_CONFIRM` payload: `HMAC(confirm_key, transcript)`.
#[must_use]
pub fn key_confirm(confirm_key: &[u8; 32], transcript: &[u8; 32]) -> [u8; 32] {
    mac(confirm_key)
        .chain_update(transcript)
        .finalize()
        .into_bytes()
        .into()
}

/// Constant-time check of a received `KEY_CONFIRM`.
#[must_use]
pub fn verify_key_confirm(confirm_key: &[u8; 32], transcript: &[u8; 32], received: &[u8]) -> bool {
    mac(confirm_key)
        .chain_update(transcript)
        .verify_slice(received)
        .is_ok()
}

/// Four 6-bit indices from the first 24 bits of `sas_seed`, most significant first.
#[must_use]
pub fn sas_indices(sas_seed: &[u8; 8]) -> [usize; 4] {
    let n = u32::from_be_bytes([0, sas_seed[0], sas_seed[1], sas_seed[2]]);
    std::array::from_fn(|i| ((n >> (18 - 6 * i)) & 0x3F) as usize)
}

#[must_use]
pub fn sas_emoji(sas_seed: &[u8; 8]) -> [&'static str; 4] {
    sas_indices(sas_seed).map(|i| SAS_EMOJI[i])
}
