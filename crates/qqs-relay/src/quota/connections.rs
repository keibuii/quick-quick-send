//! Open connections: `capacity.max_connections` for the whole relay and
//! `per_ip.max_connections` per network, counted before a connection costs
//! anything (tasks, queues), so opening sockets cannot use up the box.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use super::IpPrefix;

#[derive(Debug)]
pub struct ConnectionGate {
    max_total: u32,
    max_per_ip: u32,
    open: Mutex<Open>,
}

#[derive(Debug, Default)]
struct Open {
    total: u32,
    /// Only networks with a connection open: an entry goes at zero.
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
    pub fn new(max_total: u32, max_per_ip: u32) -> Self {
        Self {
            max_total,
            max_per_ip,
            open: Mutex::default(),
        }
    }

    /// No limit at all, for the benchmark build.
    #[must_use]
    pub fn unlimited() -> Self {
        Self::new(u32::MAX, u32::MAX)
    }

    /// A place for a new connection from `client`, if both limits allow one.
    #[must_use]
    pub fn admit(self: &Arc<Self>, client: IpPrefix) -> Option<ConnectionPermit> {
        let mut open = self.lock();
        let from_client = open.per_ip.get(&client).copied().unwrap_or(0);
        if open.total >= self.max_total || from_client >= self.max_per_ip {
            return None;
        }
        open.total += 1;
        open.per_ip.insert(client, from_client + 1);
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
        if let Some(count) = open.per_ip.get_mut(&client) {
            *count -= 1;
            if *count == 0 {
                open.per_ip.remove(&client);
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
        let gate = Arc::new(ConnectionGate::new(10, 2));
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
        let gate = Arc::new(ConnectionGate::new(2, 5));
        let _a = gate.admit(A).expect("a");
        let b = gate.admit(B).expect("b");
        assert!(gate.admit(IpPrefix::V4(3)).is_none());
        assert_eq!(gate.open(), 2);
        drop(b);
        assert_eq!(gate.open(), 1);
        assert!(gate.admit(IpPrefix::V4(3)).is_some());
    }

    #[test]
    fn closed_networks_are_forgotten() {
        let gate = Arc::new(ConnectionGate::new(10, 2));
        drop(gate.admit(A));
        assert!(gate.lock().per_ip.is_empty());
    }
}
