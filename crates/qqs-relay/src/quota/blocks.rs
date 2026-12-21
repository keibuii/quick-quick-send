//! IPv6 blocks wider than a `/64`. One subscriber often gets a `/56` (256
//! `/64`s) or a `/48`, so limits counted per `/64` alone would be worth
//! 256 times more to them. Each limit is also counted for the `/56` and the
//! `/48` around the address, at a multiple of the per-network limit: wide
//! enough for strangers who share a mobile carrier's block.

use super::IpPrefix;

/// How many times a network's limit the `/56` and the `/48` may use together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ipv6Blocks {
    pub per_56: u32,
    pub per_48: u32,
}

impl Ipv6Blocks {
    /// Blocks are not limited beyond what one network may use.
    pub const NONE: Self = Self {
        per_56: u32::MAX,
        per_48: u32::MAX,
    };

    /// Every key `ip` is counted under, with its multiple of the limit:
    /// itself, then for IPv6 its `/56` and `/48`.
    pub(super) fn scopes(self, ip: IpPrefix) -> impl Iterator<Item = (IpPrefix, u32)> {
        let wider = match ip {
            IpPrefix::V6(upper) => vec![
                (block(upper, 56), self.per_56),
                (block(upper, 48), self.per_48),
            ],
            IpPrefix::V4(_) | IpPrefix::V6Block { .. } => Vec::new(),
        };
        std::iter::once((ip, 1)).chain(wider)
    }

    /// The multiple of the limit that applies to `key`.
    pub(super) fn factor(self, key: IpPrefix) -> u32 {
        match key {
            IpPrefix::V6Block { len: 56, .. } => self.per_56,
            IpPrefix::V6Block { .. } => self.per_48,
            IpPrefix::V4(_) | IpPrefix::V6(_) => 1,
        }
    }

    /// The key a network counts under when networks, not requests, are
    /// counted (failed pairings): the widest block for IPv6.
    #[must_use]
    pub fn widest(ip: IpPrefix) -> IpPrefix {
        match ip {
            IpPrefix::V6(upper) => block(upper, 48),
            other => other,
        }
    }
}

/// `upper` holds the top 64 bits of the address.
fn block(upper: u64, len: u8) -> IpPrefix {
    let mask = u64::MAX << (64 - u32::from(len));
    IpPrefix::V6Block {
        upper: upper & mask,
        len,
    }
}

#[cfg(test)]
mod tests {
    use std::net::IpAddr;

    use super::*;

    fn v6(addr: &str) -> IpPrefix {
        IpPrefix::from(addr.parse::<IpAddr>().expect("address"))
    }

    const BLOCKS: Ipv6Blocks = Ipv6Blocks {
        per_56: 4,
        per_48: 16,
    };

    #[test]
    fn a_64_counts_under_its_56_and_48() {
        let a: Vec<_> = BLOCKS.scopes(v6("2001:db8:0:1a::1")).collect();
        let b: Vec<_> = BLOCKS.scopes(v6("2001:db8:0:1b::1")).collect();
        let c: Vec<_> = BLOCKS.scopes(v6("2001:db8:0:2a00::1")).collect();
        assert_eq!(a.len(), 3);
        assert_ne!(a[0], b[0], "different networks");
        assert_eq!(a[1], b[1], "same /56");
        assert_ne!(a[1], c[1], "another /56");
        assert_eq!(a[2], c[2], "same /48");
        assert_eq!(a[1].1, 4);
        assert_eq!(a[2].1, 16);
    }

    #[test]
    fn ipv4_has_no_wider_block() {
        let ip = IpPrefix::V4(0xC000_0201);
        assert_eq!(BLOCKS.scopes(ip).collect::<Vec<_>>(), [(ip, 1)]);
        assert_eq!(Ipv6Blocks::widest(ip), ip);
    }
}
