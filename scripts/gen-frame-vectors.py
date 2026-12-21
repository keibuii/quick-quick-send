#!/usr/bin/env python3
"""Generate protocol/test-vectors/frames.json.

Written independently of the Rust and TypeScript codecs (plain `struct`
packing from docs/design/03-wire-protocol.md) so the vectors cross-check both.

Usage: python3 scripts/gen-frame-vectors.py  (from the repo root)
"""

import json
import struct
from pathlib import Path

OUT = Path(__file__).resolve().parent.parent / "protocol" / "test-vectors" / "frames.json"

CHUNK_SIZE = 1024 * 1024
CONTROL_FRAME_MAX = 64 * 1024

MSG = {
    "HELLO": 0x01, "JOIN_ROOM": 0x02, "ROOM_JOINED": 0x03, "PEER_JOINED": 0x04,
    "PEER_LEFT": 0x05, "PEER_APPROVE": 0x06, "KICK": 0x07, "LOCK_ROOM": 0x08,
    "ROOM_CLOSED": 0x09, "INVITE_UPDATE": 0x0A, "CLOSE_ROOM": 0x0B, "LEAVE_ROOM": 0x0C,
    "PING": 0x0E, "PONG": 0x0F,
    "PAKE_MSG": 0x10, "KEY_CONFIRM": 0x11, "IDENTITY_KEY": 0x12, "ROSTER": 0x13,
    "FILE_ANNOUNCE": 0x20, "MANIFEST": 0x21, "FILE_ACCEPT": 0x22, "FILE_REJECT": 0x23,
    "KEY_WRAP": 0x24, "DATA_CHUNK": 0x25, "CHUNK_ACK": 0x26, "RESUME_REQUEST": 0x27,
    "FILE_DONE": 0x28, "FILE_VERIFIED": 0x29, "FILE_ANNOUNCE_ACK": 0x2A, "CANCEL": 0x30,
    "ERROR": 0x3F,
}
ENCRYPTED = {"IDENTITY_KEY", "ROSTER", "MANIFEST", "KEY_WRAP", "DATA_CHUNK", "FILE_DONE"}

FILE_ID = bytes(range(16))
FILE_ID_HEX = FILE_ID.hex()


PROTOCOL_VERSION = 2


def header(msg_type: int, flags: int, length: int, peer_id: int, version: int = PROTOCOL_VERSION, reserved: int = 0) -> bytes:
    return struct.pack(">BBBBII", version, msg_type, flags, reserved, length, peer_id)


def frame(name: str, peer_id: int, payload: bytes) -> bytes:
    flags = 1 if name in ENCRYPTED else 0
    return header(MSG[name], flags, len(payload), peer_id) + payload


def js(obj) -> bytes:
    return json.dumps(obj, separators=(",", ":"), ensure_ascii=False).encode()


def pattern(n: int, seed: int) -> bytes:
    return bytes((seed + i) & 0xFF for i in range(n))


valid = []
invalid = []


def ok(name: str, msg: str, peer_id: int, payload_bytes: bytes, decoded_payload) -> None:
    valid.append({
        "name": name,
        "hex": frame(msg, peer_id, payload_bytes).hex(),
        "decoded": {
            "msg_type": msg,
            "flags": 1 if msg in ENCRYPTED else 0,
            "peer_id": peer_id,
            "payload": decoded_payload,
        },
    })


def ok_json(name: str, msg: str, peer_id: int, obj) -> None:
    ok(name, msg, peer_id, js(obj), obj)


def bad(name: str, raw: bytes, error: str, stage: str) -> None:
    invalid.append({"name": name, "hex": raw.hex(), "stage": stage, "error": error})


LIMITS = {"mode": "normal", "max_file_size": 2147483648, "max_files_per_room": 200,
          "max_room_upload": 5368709120, "max_receivers": 5, "chunk_size": CHUNK_SIZE,
          "idle_ttl_seconds": 900, "disconnect_grace_seconds": 600}

# --- Session & room -------------------------------------------------------
ok_json("hello_client", "HELLO", 0,
        {"protocol_version": PROTOCOL_VERSION, "capabilities": ["wt", "ws", "resume", "invites", "member-send"],
         "client": "qqs-web/0.1.0"})
ok_json("join_room_host", "JOIN_ROOM", 0,
        {"room_code": "4821", "role": "host", "device_name": "MacBook của Huy",
         "host_token": "dGVzdC1ob3N0LXRva2VuLTMyLWJ5dGVzLWxvbmctLS0"})
ok_json("join_room_member_invite", "JOIN_ROOM", 0,
        {"room_code": "4821", "role": "member", "device_name": "iPhone 15", "invite_id": "k3Zp9q"})
ok_json("join_room_member_reconnect", "JOIN_ROOM", 0,
        {"room_code": "4821", "role": "member", "device_name": "iPhone 15",
         "session_token": "c2Vzc2lvbi10b2tlbg"})
ok_json("room_joined", "ROOM_JOINED", 0,
        {"peer_id": 3, "session_token": "c2Vzc2lvbi10b2tlbg", "limits": LIMITS,
         "send_policy": "host_and_members"})
ok_json("room_joined_host", "ROOM_JOINED", 0,
        {"peer_id": 1, "session_token": "c2Vzc2lvbi10b2tlbg", "limits": LIMITS,
         "send_policy": "host_and_members", "members": [2, 5]})
ok_json("room_joined_host_waiting", "ROOM_JOINED", 0,
        {"peer_id": 1, "session_token": "c2Vzc2lvbi10b2tlbg", "limits": LIMITS,
         "send_policy": "host_and_members", "members": [], "idle_seconds_left": 840})
ok_json("peer_joined_invite", "PEER_JOINED", 3,
        {"peer_id": 3, "device_name": "iPhone 15", "invite_id": "k3Zp9q", "reconnect": False})
ok_json("peer_left_disconnected", "PEER_LEFT", 0,
        {"peer_id": 3, "reason": "disconnected", "grace_seconds": 600})
ok_json("peer_approve", "PEER_APPROVE", 3, {"approved": True})
ok_json("kick", "KICK", 0, {"peer_id": 4, "reason": "không quen"})
ok_json("lock_room", "LOCK_ROOM", 0, {"locked": True})
ok_json("room_closed", "ROOM_CLOSED", 0, {"reason": "host_left"})
ok_json("invite_update", "INVITE_UPDATE", 0,
        {"add": ["k3Zp9q", "Xa81mT"], "remove": ["old001"], "shared_code": False})
ok_json("close_room", "CLOSE_ROOM", 0, {})
ok_json("leave_room", "LEAVE_ROOM", 0, {})
ok_json("ping", "PING", 0, {"ts": 1765951200000})
ok_json("pong", "PONG", 0, {"ts": 1765951200000})
ok_json("unknown_json_field_ignored", "LOCK_ROOM", 0, {"locked": False, "future_field": [1, 2]})

# --- Pairing & identity (binary) -----------------------------------------
# The codec carries PAKE_MSG payloads as they are; the four steps of
# crypto-spec §3 differ only in length.
pake_request = bytes([0x03])
ok("pake_msg_request", "PAKE_MSG", 1, pake_request, {"raw": pake_request.hex()})
pake = pattern(33, 0x40)
ok("pake_msg_spake2", "PAKE_MSG", 1, pake, {"raw": pake.hex()})
mac = pattern(32, 0x80)
ok("key_confirm", "KEY_CONFIRM", 3, mac, {"mac": mac.hex()})
ident = pattern(12 + 65 + 16, 0x10)
ok("identity_key_future", "IDENTITY_KEY", 1, ident, {"sealed": ident.hex()})
roster = pattern(12 + 40 + 16, 0x20)
ok("roster_future", "ROSTER", 3, roster, {"sealed": roster.hex()})

# --- File transfer --------------------------------------------------------
ok_json("file_announce_host_to_members", "FILE_ANNOUNCE", 0,
        {"file_id": FILE_ID_HEX, "size": 734003200, "chunk_size": CHUNK_SIZE,
         "total_chunks": 700, "targets": [2, 3]})
ok_json("file_announce_member_to_host", "FILE_ANNOUNCE", 0,
        {"file_id": FILE_ID_HEX, "size": 5242881, "chunk_size": CHUNK_SIZE,
         "total_chunks": 6, "targets": [1]})
ok_json("file_announce_ack_ok", "FILE_ANNOUNCE_ACK", 0, {"file_id": FILE_ID_HEX, "ok": True})
ok_json("file_announce_ack_policy", "FILE_ANNOUNCE_ACK", 0,
        {"file_id": FILE_ID_HEX, "ok": False, "code": "POLICY_VIOLATION",
         "message": "members may only target the host"})
manifest = pattern(12 + 90 + 16, 0x33)
ok("manifest", "MANIFEST", 3, manifest, {"sealed": manifest.hex()})
ok_json("file_accept", "FILE_ACCEPT", 1, {"file_id": FILE_ID_HEX})
ok_json("file_reject", "FILE_REJECT", 1, {"file_id": FILE_ID_HEX, "reason": "insufficient_storage"})
wrap = pattern(12 + 32 + 16, 0x55)
ok("key_wrap_pair_key", "KEY_WRAP", 3, FILE_ID + bytes([0x01]) + wrap,
   {"file_id": FILE_ID_HEX, "wrap_alg": 1, "sealed": wrap.hex()})
ok("key_wrap_unknown_alg_forwarded", "KEY_WRAP", 3, FILE_ID + bytes([0x09]) + pattern(7, 1),
   {"file_id": FILE_ID_HEX, "wrap_alg": 9, "sealed": pattern(7, 1).hex()})
sealed = pattern(24 + 16, 0x70)
ok("data_chunk_broadcast", "DATA_CHUNK", 0, FILE_ID + struct.pack(">I", 7) + sealed,
   {"file_id": FILE_ID_HEX, "chunk_index": 7, "sealed": sealed.hex()})
ok("data_chunk_resend_to_peer", "DATA_CHUNK", 3, FILE_ID + struct.pack(">I", 0xFFFFFFFE) + sealed,
   {"file_id": FILE_ID_HEX, "chunk_index": 0xFFFFFFFE, "sealed": sealed.hex()})
ok_json("chunk_ack", "CHUNK_ACK", 1, {"file_id": FILE_ID_HEX, "ranges": [[0, 16], [20, 32]]})
ok_json("resume_request", "RESUME_REQUEST", 1, {"file_id": FILE_ID_HEX, "missing": [[16, 20]]})
done = pattern(32 + 16, 0x90)
ok("file_done", "FILE_DONE", 0, FILE_ID + done, {"file_id": FILE_ID_HEX, "sealed": done.hex()})
ok_json("file_verified", "FILE_VERIFIED", 1, {"file_id": FILE_ID_HEX, "ok": True})
ok_json("cancel_file", "CANCEL", 0, {"file_id": FILE_ID_HEX, "reason": "user"})
ok_json("error_rate_limited", "ERROR", 0,
        {"code": "RATE_LIMITED", "message": "slow down", "retry_after": 30})

# --- Invalid: framing (fatal, connection closes) ---------------------------
hello = js({"protocol_version": PROTOCOL_VERSION, "capabilities": []})
bad("truncated_header", header(MSG["PING"], 0, 2, 0)[:7], "truncated_header", "frame")
bad("unsupported_version", header(MSG["HELLO"], 0, len(hello), 0, version=PROTOCOL_VERSION + 1) + hello,
    "unsupported_version", "frame")
bad("reserved_nonzero", header(MSG["HELLO"], 0, len(hello), 0, reserved=1) + hello,
    "reserved_nonzero", "frame")
bad("unknown_flag_bit", header(MSG["HELLO"], 0x02, len(hello), 0) + hello, "unknown_flags", "frame")
bad("data_chunk_without_encrypted_flag",
    header(MSG["DATA_CHUNK"], 0, 36, 0) + FILE_ID + bytes(20), "flag_mismatch", "frame")
bad("json_with_encrypted_flag", header(MSG["HELLO"], 1, len(hello), 0) + hello,
    "flag_mismatch", "frame")
bad("data_chunk_over_limit_header_only", header(MSG["DATA_CHUNK"], 1, CHUNK_SIZE + 65, 0),
    "length_exceeds_limit", "frame")
bad("control_over_limit_header_only", header(MSG["MANIFEST"], 1, CONTROL_FRAME_MAX + 1, 0),
    "length_exceeds_limit", "frame")
bad("truncated_payload", header(MSG["HELLO"], 0, len(hello) + 1, 0) + hello,
    "truncated_payload", "frame")
bad("trailing_bytes", header(MSG["HELLO"], 0, len(hello), 0) + hello + b"\x00",
    "trailing_bytes", "frame")

# --- Invalid: payload (answer ERROR, keep the connection) ------------------
bad("unknown_msg_type", header(0x7E, 0, 2, 0) + b"{}", "unknown_msg_type", "message")
bad("key_confirm_short_mac", frame("KEY_CONFIRM", 3, bytes(31)), "invalid_payload", "message")
bad("key_wrap_pair_key_wrong_length", frame("KEY_WRAP", 3, FILE_ID + bytes([0x01]) + bytes(59)),
    "invalid_payload", "message")
bad("data_chunk_shorter_than_tag", frame("DATA_CHUNK", 0, FILE_ID + bytes(4 + 15)),
    "invalid_payload", "message")
bad("file_done_wrong_length", frame("FILE_DONE", 0, FILE_ID + bytes(47)), "invalid_payload", "message")
bad("file_announce_empty_targets", frame("FILE_ANNOUNCE", 0, js(
    {"file_id": FILE_ID_HEX, "size": 1, "chunk_size": CHUNK_SIZE, "total_chunks": 1, "targets": []})),
    "invalid_payload", "message")
bad("file_announce_wrong_total_chunks", frame("FILE_ANNOUNCE", 0, js(
    {"file_id": FILE_ID_HEX, "size": CHUNK_SIZE + 1, "chunk_size": CHUNK_SIZE, "total_chunks": 1,
     "targets": [1]})), "invalid_payload", "message")
bad("chunk_ack_unmerged_ranges", frame("CHUNK_ACK", 1, js(
    {"file_id": FILE_ID_HEX, "ranges": [[0, 4], [4, 8]]})), "invalid_payload", "message")
bad("join_room_host_without_token", frame("JOIN_ROOM", 0, js(
    {"room_code": "4821", "role": "host", "device_name": "Mac"})), "invalid_payload", "message")
bad("file_id_uppercase_hex", frame("FILE_ACCEPT", 1, js({"file_id": FILE_ID_HEX.upper()})),
    "invalid_payload", "message")
bad("json_not_utf8_object", frame("PING", 0, b"\xff\xfe"), "invalid_payload", "message")
bad("send_policy_unknown_value", frame("ROOM_JOINED", 0, js(
    {"peer_id": 3, "session_token": "x", "limits": LIMITS, "send_policy": "anyone"})),
    "invalid_payload", "message")

doc = {
    "description": "Frame codec vectors. Generated by scripts/gen-frame-vectors.py; do not edit by hand.",
    "spec": "docs/design/03-wire-protocol.md",
    "limits": {"chunk_size": CHUNK_SIZE, "control_frame_max": CONTROL_FRAME_MAX},
    "notes": [
        "valid[].hex is one complete frame. Binary payloads must re-encode byte-for-byte; "
        "JSON payloads compare by value (key order and whitespace are not canonical).",
        "Binary payload fields: raw/mac/sealed are lowercase hex; file_id is 32 lowercase hex chars.",
        "invalid[].stage = 'frame': rejected while decoding the frame (fatal, close the connection); "
        "'message': the frame decodes but its payload is invalid (answer ERROR, keep the connection).",
    ],
    "valid": valid,
    "invalid": invalid,
}

missing = set(MSG) - {v["decoded"]["msg_type"] for v in valid}
assert not missing, f"no valid vector for {sorted(missing)}"
OUT.write_text(json.dumps(doc, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
print(f"wrote {OUT.relative_to(Path.cwd()) if OUT.is_relative_to(Path.cwd()) else OUT}: "
      f"{len(valid)} valid, {len(invalid)} invalid")
