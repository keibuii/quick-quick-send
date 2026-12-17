//! 256-bit bearer secrets (`host_token`, later `session_token`).
//!
//! Sent to clients as unpadded base64url and compared in constant time, so a
//! client cannot learn a token byte by byte from response timing.

use std::fmt;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use subtle::ConstantTimeEq;

const TOKEN_LEN: usize = 32;

#[derive(Clone)]
pub struct Token([u8; TOKEN_LEN]);

impl Token {
    /// A fresh random token from the OS CSPRNG.
    pub fn generate() -> Result<Self, getrandom::Error> {
        let mut bytes = [0; TOKEN_LEN];
        getrandom::fill(&mut bytes)?;
        Ok(Self(bytes))
    }

    /// The form handed to the client.
    #[must_use]
    pub fn encode(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.0)
    }

    /// Whether `presented` (as sent by a client) is this token.
    #[must_use]
    pub fn matches(&self, presented: &str) -> bool {
        let Ok(bytes) = URL_SAFE_NO_PAD.decode(presented) else {
            return false;
        };
        bytes.len() == TOKEN_LEN && bool::from(self.0.ct_eq(&bytes[..]))
    }
}

/// Never prints the secret, so a token in a `Debug` log line leaks nothing.
impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(..)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoded_token_matches_only_itself() {
        let a = Token::generate().expect("random");
        let b = Token::generate().expect("random");
        let encoded = a.encode();
        assert_eq!(encoded.len(), 43);
        assert!(a.matches(&encoded));
        assert!(!b.matches(&encoded));
        assert!(!a.matches(&encoded[..42]));
        assert!(!a.matches("not base64!"));
        assert!(!a.matches(""));
    }

    #[test]
    fn debug_hides_the_secret() {
        let t = Token::generate().expect("random");
        assert_eq!(format!("{t:?}"), "Token(..)");
    }
}
