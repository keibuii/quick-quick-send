//! SPAKE2 between the host (side A) and one member (side B).

use rand_core::{CryptoRng, RngCore};
use spake2::{Ed25519Group, Identity, Password, Spake2};

/// `idA` / `idB` of crypto-spec §3.
pub const ID_HOST: &[u8] = b"qqs/v1/host";
pub const ID_MEMBER: &[u8] = b"qqs/v1/member";
/// Length of a SPAKE2 message (side byte + compressed point), without the mode prefix.
pub const MESSAGE_LEN: usize = 33;
/// Length of `K_pake`.
pub const KEY_LEN: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Host,
    Member,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PakeError {
    #[error("invalid SPAKE2 message from the peer")]
    BadMessage,
    #[error("this exchange is already finished")]
    Finished,
}

/// One side of one SPAKE2 exchange. Single use.
pub struct Pake {
    state: Option<Spake2<Ed25519Group>>,
    message: Vec<u8>,
}

impl std::fmt::Debug for Pake {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pake")
            .field("finished", &self.state.is_none())
            .finish_non_exhaustive()
    }
}

impl Pake {
    /// Starts an exchange with the OS random number generator.
    #[must_use]
    pub fn start(role: Role, password: &[u8]) -> Self {
        Self::start_with_rng(role, password, rand_core::OsRng)
    }

    /// Starts an exchange with a caller-supplied RNG (tests only need this).
    #[must_use]
    pub fn start_with_rng(role: Role, password: &[u8], rng: impl CryptoRng + RngCore) -> Self {
        let pw = Password::new(password);
        let (a, b) = (Identity::new(ID_HOST), Identity::new(ID_MEMBER));
        let (state, message) = match role {
            Role::Host => Spake2::<Ed25519Group>::start_a_with_rng(&pw, &a, &b, rng),
            Role::Member => Spake2::<Ed25519Group>::start_b_with_rng(&pw, &a, &b, rng),
        };
        Self {
            state: Some(state),
            message,
        }
    }

    /// The message to send to the peer (33 bytes).
    #[must_use]
    pub fn message(&self) -> &[u8] {
        &self.message
    }

    /// Consumes the peer's message and returns `K_pake` (32 bytes). A wrong
    /// password is not detected here: both sides get different keys, and
    /// `KEY_CONFIRM` fails.
    pub fn finish(&mut self, peer_message: &[u8]) -> Result<[u8; KEY_LEN], PakeError> {
        let state = self.state.take().ok_or(PakeError::Finished)?;
        let key = state
            .finish(peer_message)
            .map_err(|_| PakeError::BadMessage)?;
        key.try_into().map_err(|_| PakeError::BadMessage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exchange(pw_host: &[u8], pw_member: &[u8]) -> ([u8; 32], [u8; 32]) {
        let mut host = Pake::start(Role::Host, pw_host);
        let mut member = Pake::start(Role::Member, pw_member);
        assert_eq!(host.message().len(), MESSAGE_LEN);
        assert_eq!(member.message().len(), MESSAGE_LEN);
        let (hm, mm) = (host.message().to_vec(), member.message().to_vec());
        (host.finish(&mm).unwrap(), member.finish(&hm).unwrap())
    }

    #[test]
    fn same_password_gives_same_key() {
        let (h, m) = exchange(b"482193", b"482193");
        assert_eq!(h, m);
    }

    #[test]
    fn wrong_password_gives_different_keys() {
        let (h, m) = exchange(b"482193", b"482194");
        assert_ne!(h, m);
    }

    #[test]
    fn sessions_are_fresh() {
        assert_ne!(exchange(b"1", b"1").0, exchange(b"1", b"1").0);
    }

    #[test]
    fn two_hosts_cannot_pair() {
        let mut a = Pake::start(Role::Host, b"1");
        let b = Pake::start(Role::Host, b"1");
        assert_eq!(a.finish(b.message()), Err(PakeError::BadMessage));
    }

    #[test]
    fn rejects_garbage_and_reuse() {
        let mut a = Pake::start(Role::Host, b"1");
        assert_eq!(a.finish(&[0x42; 5]), Err(PakeError::BadMessage));
        assert_eq!(a.finish(&[0x42; 33]), Err(PakeError::Finished));
    }
}
