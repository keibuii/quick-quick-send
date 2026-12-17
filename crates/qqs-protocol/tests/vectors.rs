//! Runs `protocol/test-vectors/frames.json` against the codec.
//! The TypeScript codec runs the same file.
#![allow(clippy::unwrap_used)] // test helpers: a panic is a test failure

use bytes::{Bytes, BytesMut};
use qqs_protocol::{
    ControlMessage, Frame, FrameDecoder, FrameLimits, Message, MsgType, decode_frame,
};
use serde_json::{Value, json};

const VECTORS: &str = include_str!("../../../protocol/test-vectors/frames.json");

fn vectors() -> Value {
    serde_json::from_str(VECTORS).expect("frames.json is valid JSON")
}

fn limits(doc: &Value) -> FrameLimits {
    let l = &doc["limits"];
    FrameLimits::new(
        l["chunk_size"].as_u64().unwrap() as u32,
        l["control_frame_max"].as_u64().unwrap() as u32,
    )
}

fn unhex(s: &str) -> Bytes {
    assert!(s.len().is_multiple_of(2), "odd hex length");
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect::<Vec<u8>>()
        .into()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Binary payloads as the vector file describes them.
fn binary_value(m: &Message) -> Value {
    match m {
        Message::PakeMsg(b) => json!({ "raw": hex(b) }),
        Message::KeyConfirm(b) => json!({ "mac": hex(b) }),
        Message::Manifest(b) | Message::IdentityKey(b) | Message::Roster(b) => {
            json!({ "sealed": hex(b) })
        }
        Message::KeyWrap(k) => json!({
            "file_id": k.file_id.to_string(),
            "wrap_alg": k.wrap_alg.to_u8(),
            "sealed": hex(&k.sealed),
        }),
        Message::DataChunk(c) => json!({
            "file_id": c.file_id.to_string(),
            "chunk_index": c.chunk_index,
            "sealed": hex(&c.sealed),
        }),
        Message::FileDone(d) => {
            json!({ "file_id": d.file_id.to_string(), "sealed": hex(&d.sealed) })
        }
        Message::Control(_) => unreachable!("control messages compare by value"),
    }
}

/// Feeds `wire` one byte at a time and collects every frame.
fn stream_decode(
    wire: &[u8],
    limits: FrameLimits,
) -> Result<Vec<Frame>, qqs_protocol::DecodeError> {
    let mut dec = FrameDecoder::new(limits);
    let mut buf = BytesMut::new();
    let mut out = Vec::new();
    for &b in wire {
        buf.extend_from_slice(&[b]);
        while let Some(f) = dec.decode(&mut buf)? {
            out.push(f);
        }
    }
    Ok(out)
}

#[test]
fn valid_vectors_decode_and_reencode() {
    let doc = vectors();
    let limits = limits(&doc);
    let valid = doc["valid"].as_array().unwrap();
    assert!(!valid.is_empty());

    for v in valid {
        let name = v["name"].as_str().unwrap();
        let wire = unhex(v["hex"].as_str().unwrap());
        let d = &v["decoded"];

        let frame = decode_frame(&wire, &limits).unwrap_or_else(|e| panic!("{name}: {e}"));
        let msg_type = MsgType::from_name(d["msg_type"].as_str().unwrap()).unwrap();
        assert_eq!(frame.msg_type, msg_type, "{name}: msg_type");
        assert_eq!(
            u64::from(frame.flags.bits()),
            d["flags"].as_u64().unwrap(),
            "{name}: flags"
        );
        assert_eq!(
            u64::from(frame.peer_id),
            d["peer_id"].as_u64().unwrap(),
            "{name}: peer_id"
        );

        let msg = frame.message().unwrap_or_else(|e| panic!("{name}: {e}"));
        match &msg {
            Message::Control(c) => {
                let expected_json = serde_json::to_vec(&d["payload"]).unwrap();
                let expected = ControlMessage::decode(msg_type, &expected_json).unwrap();
                assert_eq!(c, &expected, "{name}: payload");
                let rebuilt = Frame::control(frame.peer_id, c).to_bytes();
                let again = decode_frame(&rebuilt, &limits).unwrap().message().unwrap();
                assert_eq!(again, msg, "{name}: JSON round trip");
            }
            _ => {
                assert_eq!(binary_value(&msg), d["payload"], "{name}: payload");
                assert_eq!(
                    frame.to_bytes(),
                    wire,
                    "{name}: re-encode is byte-identical"
                );
            }
        }

        let streamed = stream_decode(&wire, limits).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(streamed, vec![frame], "{name}: stream decoder");
    }
}

#[test]
fn every_known_msg_type_has_a_valid_vector() {
    let doc = vectors();
    let covered: Vec<&str> = doc["valid"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["decoded"]["msg_type"].as_str().unwrap())
        .collect();
    for t in MsgType::ALL {
        let name = t.name().unwrap();
        assert!(covered.contains(&name), "no vector for {name}");
    }
}

#[test]
fn invalid_vectors_fail_with_expected_error() {
    let doc = vectors();
    let limits = limits(&doc);

    for v in doc["invalid"].as_array().unwrap() {
        let name = v["name"].as_str().unwrap();
        let wire = unhex(v["hex"].as_str().unwrap());
        let expected = v["error"].as_str().unwrap();

        match v["stage"].as_str().unwrap() {
            "frame" => {
                let err = decode_frame(&wire, &limits).expect_err(name);
                assert_eq!(err.code(), expected, "{name}");
                assert!(err.is_fatal(), "{name}: framing errors are fatal");

                // A byte stream cannot tell "truncated" from "not arrived yet",
                // and extra bytes are the start of the next frame.
                let streamed = stream_decode(&wire, limits);
                match expected {
                    "truncated_header" | "truncated_payload" => {
                        assert_eq!(streamed, Ok(vec![]), "{name}: stream waits for more")
                    }
                    "trailing_bytes" => assert_eq!(streamed.unwrap().len(), 1, "{name}"),
                    _ => assert_eq!(streamed.expect_err(name).code(), expected, "{name}: stream"),
                }
            }
            "message" => {
                let frame = decode_frame(&wire, &limits).unwrap_or_else(|e| panic!("{name}: {e}"));
                let err = frame.message().expect_err(name);
                assert_eq!(err.code(), expected, "{name}");
                assert!(
                    !err.is_fatal(),
                    "{name}: payload errors keep the connection"
                );
            }
            other => panic!("{name}: unknown stage {other}"),
        }
    }
}
