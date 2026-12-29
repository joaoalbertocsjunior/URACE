//! Eclipse-attack defence: monitor inbound/outbound connection ratios per ASN prefix.
//!
//! An eclipse attack saturates a node's inbound connection slots with adversarial
//! peers from the same network block, isolating it from honest peers.
//!
//! This monitor tracks per-/24-subnet inbound vs outbound counts and rejects new
//! inbound connections when a single subnet would exceed `max_inbound_fraction`
//! of all inbound connections.

use crate::net_utils;
use std::collections::HashMap;

/// Maximum fraction of total inbound connections a single /24 subnet may hold.
/// When exceeded, new inbound peers from that subnet are rejected.
pub const MAX_INBOUND_SUBNET_FRACTION: f64 = 0.70;

/// Minimum total inbound connections before the fraction check applies.
/// Below this threshold, all inbound connections are accepted (bootstrap phase).
pub const MIN_CONNECTIONS_FOR_ENFORCEMENT: usize = 10;

/// Direction of a peer connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionDirection {
    Inbound,
    Outbound,
}

/// Result of an inbound admission check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InboundAdmissionResult {
    Admitted,
    EclipseRisk {
        subnet: String,
        inbound_from_subnet: usize,
        total_inbound: usize,
    },
}

/// Monitors inbound and outbound connection counts per /24 subnet.
pub struct InboundMonitor {
    /// subnet_prefix -> (inbound_count, outbound_count)
    counts: HashMap<String, (usize, usize)>,
    max_inbound_fraction: f64,
    min_connections: usize,
}

impl InboundMonitor {
    pub fn new() -> Self {
        InboundMonitor {
            counts: HashMap::new(),
            max_inbound_fraction: MAX_INBOUND_SUBNET_FRACTION,
            min_connections: MIN_CONNECTIONS_FOR_ENFORCEMENT,
        }
    }

    pub fn with_config(max_inbound_fraction: f64, min_connections: usize) -> Self {
        InboundMonitor {
            counts: HashMap::new(),
            max_inbound_fraction: max_inbound_fraction.clamp(0.1, 1.0),
            min_connections,
        }
    }

    /// Check whether admitting a new INBOUND peer from `endpoint` is safe.
    ///
    /// Returns `EclipseRisk` if the peer's subnet would exceed `max_inbound_fraction`
    /// of all current inbound connections (only after `min_connections` are established).
    pub fn check_inbound(&self, endpoint: &str) -> InboundAdmissionResult {
        let subnet = net_utils::subnet_prefix_str(endpoint).unwrap_or_default();
        let total_inbound: usize = self.counts.values().map(|(i, _)| i).sum();

        if total_inbound < self.min_connections {
            return InboundAdmissionResult::Admitted;
        }

        let subnet_inbound = self.counts.get(&subnet).map(|(i, _)| *i).unwrap_or(0);
        let new_total = total_inbound + 1;
        let new_subnet_total = subnet_inbound + 1;
        let fraction = new_subnet_total as f64 / new_total as f64;

        if fraction > self.max_inbound_fraction {
            InboundAdmissionResult::EclipseRisk {
                subnet,
                inbound_from_subnet: subnet_inbound,
                total_inbound,
            }
        } else {
            InboundAdmissionResult::Admitted
        }
    }

    /// Record a connection (inbound or outbound) from `endpoint`.
    pub fn record_connection(&mut self, endpoint: &str, direction: ConnectionDirection) {
        let subnet = net_utils::subnet_prefix_str(endpoint).unwrap_or_default();
        let entry = self.counts.entry(subnet).or_insert((0, 0));
        match direction {
            ConnectionDirection::Inbound => entry.0 += 1,
            ConnectionDirection::Outbound => entry.1 += 1,
        }
    }

    /// Remove a connection when a peer disconnects.
    pub fn remove_connection(&mut self, endpoint: &str, direction: ConnectionDirection) {
        let subnet = net_utils::subnet_prefix_str(endpoint).unwrap_or_default();
        if let Some(entry) = self.counts.get_mut(&subnet) {
            match direction {
                ConnectionDirection::Inbound => {
                    if entry.0 > 0 {
                        entry.0 -= 1;
                    }
                }
                ConnectionDirection::Outbound => {
                    if entry.1 > 0 {
                        entry.1 -= 1;
                    }
                }
            }
            if entry.0 == 0 && entry.1 == 0 {
                self.counts.remove(&subnet);
            }
        }
    }

    /// Total inbound connections across all subnets.
    pub fn total_inbound(&self) -> usize {
        self.counts.values().map(|(i, _)| i).sum()
    }

    /// Total outbound connections across all subnets.
    pub fn total_outbound(&self) -> usize {
        self.counts.values().map(|(_, o)| o).sum()
    }
}

impl Default for InboundMonitor {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subnet_prefix_ipv4() {
        use crate::net_utils::subnet_prefix_str;
        assert_eq!(subnet_prefix_str("1.2.3.4:9000"), Some("1.2.3".into()));
        assert_eq!(subnet_prefix_str("10.0.0.1:0"), Some("10.0.0".into()));
    }

    #[test]
    fn below_min_connections_always_admits() {
        let monitor = InboundMonitor::with_config(0.70, 10);
        // With only 5 inbound recorded, enforcement has not kicked in.
        // Add 5 inbound from same subnet first
        let mut m = monitor;
        for i in 0..5 {
            m.record_connection(
                &format!("1.2.3.{}:9000", i + 1),
                ConnectionDirection::Inbound,
            );
        }
        // 5 inbound < 10 (min_connections) → still admits
        let r = m.check_inbound("1.2.3.100:9000");
        assert_eq!(r, InboundAdmissionResult::Admitted);
    }

    #[test]
    fn eclipse_risk_detected_above_fraction() {
        let mut m = InboundMonitor::with_config(0.70, 3);
        // Record 3 inbound from same subnet (1.2.3.x) and 1 from different
        for i in 0..3 {
            m.record_connection(
                &format!("1.2.3.{}:9000", i + 1),
                ConnectionDirection::Inbound,
            );
        }
        m.record_connection("5.6.7.1:9000", ConnectionDirection::Inbound);
        // 4 total inbound ≥ min_connections(3).
        // Adding another from 1.2.3.x: subnet would have 4/5 = 80% > 70%.
        let r = m.check_inbound("1.2.3.99:9000");
        assert!(
            matches!(r, InboundAdmissionResult::EclipseRisk { .. }),
            "should detect eclipse risk: {:?}",
            r
        );
    }

    #[test]
    fn diverse_inbound_admitted() {
        let mut m = InboundMonitor::with_config(0.70, 3);
        // 3 from different subnets
        m.record_connection("1.2.3.1:9000", ConnectionDirection::Inbound);
        m.record_connection("4.5.6.1:9000", ConnectionDirection::Inbound);
        m.record_connection("7.8.9.1:9000", ConnectionDirection::Inbound);
        // Adding from a 4th different subnet: 1/4 = 25% < 70%
        let r = m.check_inbound("10.11.12.1:9000");
        assert_eq!(r, InboundAdmissionResult::Admitted);
    }

    #[test]
    fn remove_connection_decrements_count() {
        let mut m = InboundMonitor::new();
        m.record_connection("1.2.3.1:9000", ConnectionDirection::Inbound);
        m.record_connection("1.2.3.2:9000", ConnectionDirection::Inbound);
        assert_eq!(m.total_inbound(), 2);
        m.remove_connection("1.2.3.1:9000", ConnectionDirection::Inbound);
        assert_eq!(m.total_inbound(), 1);
    }

    #[test]
    fn outbound_tracking_independent() {
        let mut m = InboundMonitor::new();
        m.record_connection("1.2.3.1:9000", ConnectionDirection::Outbound);
        m.record_connection("1.2.3.2:9000", ConnectionDirection::Outbound);
        assert_eq!(m.total_outbound(), 2);
        assert_eq!(m.total_inbound(), 0);
    }
}
