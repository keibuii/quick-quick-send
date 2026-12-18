//! Config value types written with units: sizes, durations, bitrates, rates
//! and CIDR networks.

use std::fmt;
use std::net::IpAddr;
use std::str::FromStr;
use std::time::Duration;

use serde::Deserialize;

/// Accepts either a TOML integer or a string with a unit.
#[derive(Deserialize)]
#[serde(untagged)]
enum IntOrStr {
    Int(u64),
    Str(String),
}

/// A size in bytes: `"2GiB"`, `"8TB"`, `"256KiB"` or a plain integer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(try_from = "IntOrStr")]
pub struct ByteSize(pub u64);

impl FromStr for ByteSize {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        const UNITS: &[(&str, u64)] = &[
            ("TiB", 1 << 40),
            ("GiB", 1 << 30),
            ("MiB", 1 << 20),
            ("KiB", 1 << 10),
            ("TB", 1_000_000_000_000),
            ("GB", 1_000_000_000),
            ("MB", 1_000_000),
            ("KB", 1_000),
            ("B", 1),
        ];
        let (n, mult) = split_unit(s, UNITS).ok_or_else(|| format!("invalid size {s:?}"))?;
        n.checked_mul(mult)
            .map(Self)
            .ok_or_else(|| format!("size {s:?} overflows"))
    }
}

impl TryFrom<IntOrStr> for ByteSize {
    type Error = String;
    fn try_from(v: IntOrStr) -> Result<Self, String> {
        match v {
            IntOrStr::Int(n) => Ok(Self(n)),
            IntOrStr::Str(s) => s.parse(),
        }
    }
}

/// A duration: `"500ms"`, `"2s"`, `"15m"`, `"3h"`, `"1d"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(try_from = "String")]
pub struct Dur(pub Duration);

impl FromStr for Dur {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        const UNITS: &[(&str, u64)] = &[
            ("ms", 1),
            ("s", 1_000),
            ("m", 60_000),
            ("h", 3_600_000),
            ("d", 86_400_000),
        ];
        let (n, mult) = split_unit(s, UNITS).ok_or_else(|| format!("invalid duration {s:?}"))?;
        n.checked_mul(mult)
            .map(|ms| Self(Duration::from_millis(ms)))
            .ok_or_else(|| format!("duration {s:?} overflows"))
    }
}

impl TryFrom<String> for Dur {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        s.parse()
    }
}

/// A bandwidth in bits per second: `"400Mbit/s"`, `"1Gbit/s"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(try_from = "String")]
pub struct Bitrate(pub u64);

impl Bitrate {
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "used by the egress token buckets, the next Phase 1 step"
        )
    )]
    #[must_use]
    pub fn bytes_per_sec(self) -> u64 {
        self.0 / 8
    }
}

impl FromStr for Bitrate {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        const UNITS: &[(&str, u64)] = &[
            ("Gbit/s", 1_000_000_000),
            ("Mbit/s", 1_000_000),
            ("Kbit/s", 1_000),
            ("bit/s", 1),
        ];
        let (n, mult) = split_unit(s, UNITS).ok_or_else(|| format!("invalid bitrate {s:?}"))?;
        n.checked_mul(mult)
            .map(Self)
            .ok_or_else(|| format!("bitrate {s:?} overflows"))
    }
}

impl TryFrom<String> for Bitrate {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        s.parse()
    }
}

/// `count` events per `per`: `"10/hour"`, `"30/min"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Rate {
    pub count: u32,
    pub per: Duration,
}

impl FromStr for Rate {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let bad = || format!("invalid rate {s:?} (expected e.g. \"10/hour\")");
        let (count, unit) = s.split_once('/').ok_or_else(bad)?;
        let count: u32 = count.trim().parse().map_err(|_| bad())?;
        let per = match unit.trim() {
            "s" | "sec" | "second" => Duration::from_secs(1),
            "min" | "minute" => Duration::from_secs(60),
            "h" | "hour" => Duration::from_secs(3600),
            "d" | "day" => Duration::from_secs(86_400),
            _ => return Err(bad()),
        };
        if count == 0 {
            return Err(format!("rate {s:?} must allow at least 1 event"));
        }
        Ok(Self { count, per })
    }
}

impl TryFrom<String> for Rate {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        s.parse()
    }
}

/// An IP network in CIDR notation: `"10.0.0.0/16"`, `"::1/128"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct IpNet {
    addr: IpAddr,
    prefix: u8,
}

impl IpNet {
    #[must_use]
    pub fn contains(&self, ip: IpAddr) -> bool {
        let ip = match ip {
            IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
            IpAddr::V4(_) => ip,
        };
        match (self.addr, ip) {
            (IpAddr::V4(net), IpAddr::V4(ip)) => prefix_eq(
                u128::from(net.to_bits()),
                u128::from(ip.to_bits()),
                32,
                self.prefix,
            ),
            (IpAddr::V6(net), IpAddr::V6(ip)) => {
                prefix_eq(net.to_bits(), ip.to_bits(), 128, self.prefix)
            }
            _ => false,
        }
    }
}

fn prefix_eq(a: u128, b: u128, bits: u8, prefix: u8) -> bool {
    let shift = bits - prefix;
    shift >= bits || (a >> shift) == (b >> shift)
}

impl FromStr for IpNet {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let bad = || format!("invalid network {s:?} (expected CIDR, e.g. \"10.0.0.0/16\")");
        let (addr, prefix) = s.split_once('/').ok_or_else(bad)?;
        let addr: IpAddr = addr.parse().map_err(|_| bad())?;
        let prefix: u8 = prefix.parse().map_err(|_| bad())?;
        let max = if addr.is_ipv4() { 32 } else { 128 };
        if prefix > max {
            return Err(bad());
        }
        Ok(Self { addr, prefix })
    }
}

impl TryFrom<String> for IpNet {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        s.parse()
    }
}

impl fmt::Display for IpNet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.addr, self.prefix)
    }
}

/// Splits `"<integer><unit>"` (whitespace allowed between) and returns the
/// integer and the unit's multiplier. Units are matched in order, so longer
/// suffixes must come first.
fn split_unit(s: &str, units: &[(&str, u64)]) -> Option<(u64, u64)> {
    let s = s.trim();
    units.iter().find_map(|&(unit, mult)| {
        let n = s.strip_suffix(unit)?.trim_end();
        if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        Some((n.parse().ok()?, mult))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_sizes() {
        assert_eq!("256KiB".parse(), Ok(ByteSize(256 * 1024)));
        assert_eq!("1 MiB".parse(), Ok(ByteSize(1 << 20)));
        assert_eq!("400GiB".parse(), Ok(ByteSize(400 << 30)));
        assert_eq!("8TB".parse(), Ok(ByteSize(8_000_000_000_000)));
        assert_eq!("12B".parse(), Ok(ByteSize(12)));
        for bad in ["", "GiB", "1.5GiB", "-1MiB", "10 parsecs", "99999999999TiB"] {
            assert!(bad.parse::<ByteSize>().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn durations() {
        assert_eq!("500ms".parse(), Ok(Dur(Duration::from_millis(500))));
        assert_eq!("15m".parse(), Ok(Dur(Duration::from_secs(900))));
        assert_eq!("3h".parse(), Ok(Dur(Duration::from_secs(10_800))));
        for bad in ["", "5", "1.5s", "2w"] {
            assert!(bad.parse::<Dur>().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn bitrates_and_rates() {
        assert_eq!("200Mbit/s".parse(), Ok(Bitrate(200_000_000)));
        assert!("200MB/s".parse::<Bitrate>().is_err());
        assert_eq!(
            "30/min".parse(),
            Ok(Rate {
                count: 30,
                per: Duration::from_secs(60)
            })
        );
        assert!("0/min".parse::<Rate>().is_err());
        assert!("30/fortnight".parse::<Rate>().is_err());
    }

    #[test]
    fn ip_networks() {
        let net: IpNet = "10.0.0.0/16".parse().expect("v4 net");
        assert!(net.contains("10.0.255.1".parse().expect("ip")));
        assert!(!net.contains("10.1.0.1".parse().expect("ip")));
        assert!(net.contains("::ffff:10.0.1.2".parse().expect("mapped ip")));
        let all: IpNet = "0.0.0.0/0".parse().expect("any");
        assert!(all.contains("8.8.8.8".parse().expect("ip")));
        let v6: IpNet = "2001:db8::/32".parse().expect("v6 net");
        assert!(v6.contains("2001:db8:1::5".parse().expect("ip")));
        assert!(!v6.contains("10.0.0.1".parse().expect("ip")));
        assert!("10.0.0.0/33".parse::<IpNet>().is_err());
        assert!("10.0.0.0".parse::<IpNet>().is_err());
    }
}
