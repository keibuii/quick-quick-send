#![allow(clippy::unwrap_used)]
//! Runs protocol/test-vectors/crypto/pairing.json.

use qqs_crypto_wasm::pake::{Pake, Role};
use qqs_crypto_wasm::schedule::{self, PakeMessages, SAS_EMOJI};
use serde::Deserialize;

#[derive(Deserialize)]
struct Doc {
    sas_emoji: Vec<String>,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    mode: u8,
    room_code: String,
    peer_id: u32,
    invite_id: String,
    k_pake: String,
    pake_msg_host: String,
    pake_msg_member: String,
    expected: Expected,
}

#[derive(Deserialize)]
struct Expected {
    context: String,
    commit: String,
    pair_key: String,
    confirm_host: String,
    confirm_member: String,
    sas_seed: String,
    transcript: String,
    key_confirm_host: String,
    key_confirm_member: String,
    sas_indices: Vec<usize>,
    sas_emoji: Vec<String>,
}

fn doc() -> Doc {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../protocol/test-vectors/crypto/pairing.json"
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn sas_table_matches() {
    assert_eq!(doc().sas_emoji, SAS_EMOJI);
}

#[test]
fn key_schedule_matches_vectors() {
    for c in doc().cases {
        let e = &c.expected;
        let ctx = schedule::context(&c.room_code, c.peer_id, &c.invite_id);
        assert_eq!(hex::encode(&ctx), e.context, "{}", c.name);
        let k: [u8; 32] = hex::decode(&c.k_pake).unwrap().try_into().unwrap();
        let keys = schedule::derive(&k, &ctx);
        assert_eq!(hex::encode(keys.pair_key), e.pair_key, "{}", c.name);
        assert_eq!(hex::encode(keys.confirm_host), e.confirm_host, "{}", c.name);
        assert_eq!(
            hex::encode(keys.confirm_member),
            e.confirm_member,
            "{}",
            c.name
        );
        assert_eq!(hex::encode(keys.sas_seed), e.sas_seed, "{}", c.name);
        let spake2_host = hex::decode(&c.pake_msg_host).unwrap();
        let commit = schedule::commitment(&ctx, &spake2_host);
        assert_eq!(hex::encode(commit), e.commit, "{}", c.name);
        let messages = PakeMessages {
            mode: c.mode,
            commit: &commit,
            spake2_member: &hex::decode(&c.pake_msg_member).unwrap(),
            spake2_host: &spake2_host,
        };
        let t = schedule::transcript(&ctx, messages);
        assert_eq!(hex::encode(t), e.transcript, "{}", c.name);
        let host_mac = schedule::key_confirm(&keys.confirm_host, &t);
        assert_eq!(hex::encode(host_mac), e.key_confirm_host, "{}", c.name);
        assert_eq!(
            hex::encode(schedule::key_confirm(&keys.confirm_member, &t)),
            e.key_confirm_member
        );
        assert!(schedule::verify_key_confirm(
            &keys.confirm_host,
            &t,
            &host_mac
        ));
        assert!(!schedule::verify_key_confirm(
            &keys.confirm_member,
            &t,
            &host_mac
        ));
        assert_eq!(
            schedule::sas_indices(&keys.sas_seed).to_vec(),
            e.sas_indices,
            "{}",
            c.name
        );
        assert_eq!(
            schedule::sas_emoji(&keys.sas_seed).to_vec(),
            e.sas_emoji,
            "{}",
            c.name
        );
    }
}

/// Full pairing: SPAKE2 then the schedule; both sides agree on everything.
#[test]
fn end_to_end_pairing_agrees() {
    let pin = b"482193";
    let mut host = Pake::start(Role::Host, pin);
    let mut member = Pake::start(Role::Member, pin);
    let msg_host = host.message().to_vec();
    let msg_member = member.message().to_vec();
    let ctx = schedule::context("4821", 2, "");
    let commit = schedule::commitment(&ctx, &msg_host);
    let kh = schedule::derive(&host.finish(&msg_member).unwrap(), &ctx);
    // The member opens the commitment before using the host's message.
    assert_eq!(schedule::commitment(&ctx, &msg_host), commit);
    let km = schedule::derive(&member.finish(&msg_host).unwrap(), &ctx);
    assert_eq!(kh, km);
    let messages = PakeMessages {
        mode: 0x01,
        commit: &commit,
        spake2_member: &msg_member,
        spake2_host: &msg_host,
    };
    let t = schedule::transcript(&ctx, messages);
    let from_member = schedule::key_confirm(&km.confirm_member, &t);
    assert!(schedule::verify_key_confirm(
        &kh.confirm_member,
        &t,
        &from_member
    ));
    assert_eq!(
        schedule::sas_emoji(&kh.sas_seed),
        schedule::sas_emoji(&km.sas_seed)
    );
}
