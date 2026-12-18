// Decode failures. The codes are shared with the Rust codec
// (DecodeError::code in crates/qqs-protocol/src/error.rs) and the vectors.

export type DecodeErrorCode =
  | 'truncated_header'
  | 'unsupported_version'
  | 'reserved_nonzero'
  | 'unknown_flags'
  | 'flag_mismatch'
  | 'length_exceeds_limit'
  | 'truncated_payload'
  | 'trailing_bytes'
  | 'unknown_msg_type'
  | 'invalid_payload';

export interface DecodeError {
  code: DecodeErrorCode;
  /** For logs only; never shown to users. */
  reason: string;
}

export function decodeError(code: DecodeErrorCode, reason: string): DecodeError {
  return { code, reason };
}

/**
 * Framing errors leave the byte stream in an unknown state: close the
 * connection. Payload errors are answered with ERROR and the session goes on.
 */
export function isFatal(error: DecodeError): boolean {
  return error.code !== 'unknown_msg_type' && error.code !== 'invalid_payload';
}
