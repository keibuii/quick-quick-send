//! Open connections: `capacity.max_connections` for the whole relay and
//! `per_ip.max_connections` per network, counted before a connection costs
//! anything (tasks, queues), so opening sockets cannot use up the box.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use super::{IpPrefix, Ipv6Blocks};

#[derive(Debug)]
pub struct ConnectionGate {
    max_total: u32,
    max_per_ip: u32,
    blocks: Ipv6Blocks,
    open: Mutex<Open>,
}

#[derive(Debug, Default)]
struct Open {
    total: u32,
    /// Only networks (and IPv6 blocks) with a connection open: an entry
    /// goes at zero.
    per_ip: HashMap<IpPrefix, u32>,
}

/// Holds one connection's place; dropping it frees the place.
#[derive(Debug)]
pub struct ConnectionPermit {
    gate: Arc<ConnectionGate>,
    client: IpPrefix,
}

impl ConnectionGate {
    #[must_use]
    pub fn new(max_total: u32, max_per_ip: u32, blocks: Ipv6Blocks) -> Self {
        Self {
            max_total,
            max_per_ip,
            blocks,
            open: Mutex::default(),
        }
    }

    /// No limit at all, for the benchmark build.
    #[must_use]
    pub fn unlimited() -> Self {
        Self::new(u32::MAX, u32::MAX, Ipv6Blocks::NONE)
    }

    /// A place for a new connection from `client`, if the relay, its network
    /// and the IPv6 blocks around it all have one.
    #[must_use]
    pub fn admit(self: &Arc<Self>, client: IpPrefix) -> Option<ConnectionPermit> {
        let mut open = self.lock();
        let full = self.blocks.scopes(client).any(|(key, factor)| {
            open.per_ip.get(&key).copied().unwrap_or(0) >= self.max_per_ip.saturating_mul(factor)
        });
        if open.total >= self.max_total || full {
            return None;
        }
        open.total += 1;
        for (key, _) in self.blocks.scopes(client) {
            *open.per_ip.entry(key).or_insert(0) += 1;
        }
        Some(ConnectionPermit {
            gate: self.clone(),
            client,
        })
    }

    /// Connections open right now.
    #[must_use]
    pub fn open(&self) -> u32 {
        self.lock().total
    }

    fn release(&self, client: IpPrefix) {
        let mut open = self.lock();
        open.total = open.total.saturating_sub(1);
        for (key, _) in self.blocks.scopes(client) {
            if let Some(count) = open.per_ip.get_mut(&key) {
                *count -= 1;
                if *count == 0 {
                    open.per_ip.remove(&key);
                }
            }
        }
    }

    /// The counters stay consistent under a panic: each update is one step.
    fn lock(&self) -> std::sync::MutexGuard<'_, Open> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for ConnectionPermit {
    fn drop(&mut self) {
        self.gate.release(self.client);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: IpPrefix = IpPrefix::V4(1);
    const B: IpPrefix = IpPrefix::V4(2);

    #[test]
    fn one_network_cannot_take_every_place() {
        let gate = Arc::new(ConnectionGate::new(10, 2, Ipv6Blocks::NONE));
        let first = gate.admit(A).expect("first");
        let _second = gate.admit(A).expect("second");
        assert!(gate.admit(A).is_none(), "over the per-IP limit");
        assert!(gate.admit(B).is_some(), "another network still gets in");
        drop(first);
        assert!(
            gate.admit(A).is_some(),
            "a closed connection frees its place"
        );
    }

    #[test]
    fn the_relay_total_is_capped() {
        let gate = Arc::new(ConnectionGate::new(2, 5, Ipv6Blocks::NONE));
        let _a = gate.admit(A).expect("a");
        let b = gate.admit(B).expect("b");
        assert!(gate.admit(IpPrefix::V4(3)).is_none());
        assert_eq!(gate.open(), 2);
        drop(b);
        assert_eq!(gate.open(), 1);
        assert!(gate.admit(IpPrefix::V4(3)).is_some());
    }

    #[test]
    fn networks_of_one_56_share_its_multiple() {
        let blocks = Ipv6Blocks {
            per_56: 2,
            per_48: 100,
        };
        let gate = Arc::new(ConnectionGate::new(100, 1, blocks));
        let net =
            |n: u16| IpPrefix::from(std::net::IpAddr::from([0x2001, 0xdb8, 0, n, 0, 0, 0, 1]));
        let _a = gate.admit(net(1)).expect("a");
        let b = gate.admit(net(2)).expect("b");
        assert!(gate.admit(net(3)).is_none(), "the /56 holds 2 × 1");
        drop(b);
        assert!(gate.admit(net(3)).is_some());
    }

    #[test]
    fn closed_networks_are_forgotten() {
        let gate = Arc::new(ConnectionGate::new(10, 2, Ipv6Blocks::NONE));
        drop(gate.admit(A));
        assert!(gate.lock().per_ip.is_empty());
    }
}
