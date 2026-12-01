//! M25 — Sybil admission gate: rate-limit new peer admissions per /24 subnet.
//!
//! # Known limitation — cross-node distributed sybil (future milestone)
//!
//! This gate is per-node: each node enforces `MAX_NEW_PEERS_PER_SUBNET_PER_HOUR`
//! independently. An attacker with 100 peers across 20 nodes can place ≤5 peers
//! per /24 on each node while exceeding the global subnet quota. Closing this
//! requires a DHT-backed shared admission registry (cross-node gossip of subnet
//! counts) — a separate milestone that needs distributed consensus infrastructure
//! not yet present in this codebase.
//!
//! # Known limitation — peer cap circumvention via multiple identities
//!
//! The 50-UNIT peer cap (`PEER_CAP` in `credit_ledger.rs`) is enforced per
//! identity. A participant can create N distinct peer IDs, each accumulating up
//! to 50 UNIT, making total supply unbounded across identities. This is inherent
//! to a permissionless identity model and cannot be closed without a Sybil-resistant
//! identity layer (e.g. proof-of-work, stake-weighted identity, or a trusted
//! identity oracle). Planned for a future identity-binding milestone.

use crate::net_utils;
use std::collections::{HashMap, VecDeque};

pub const MAX_NEW_PEERS_PER_SUBNET_PER_HOUR: usize = 5;
pub const SYBIL_WINDOW_SECS: u64 = 3_600;

/// Sliding-window Sybil admission gate keyed by /24 IPv4 subnet (or /48 IPv6).
pub struct SybilGate {
    /// subnet_prefix (first 3 octets of IPv4, or /48 of IPv6) -> VecDeque<admission_unix>
    admissions: HashMap<String, VecDeque<u64>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SybilAdmissionResult {
    Allowed,
    Blocked { subnet: String, admitted_in_window: usize },
}

impl SybilGate {
    pub fn new() -> Self {
        SybilGate {
            admissions: HashMap::new(),
        }
    }

    /// Sliding-window gate: allow up to MAX_NEW_PEERS_PER_SUBNET_PER_HOUR per subnet per hour.
    pub fn check_and_record(&mut self, peer_addr: &str, now_unix: u64) -> SybilAdmissionResult {
        let subnet = net_utils::subnet_prefix_str(peer_addr).unwrap_or_default();
        let window = self.admissions.entry(subnet.clone()).or_default();

        // Evict entries outside the sliding window.
        let cutoff = now_unix.saturating_sub(SYBIL_WINDOW_SECS);
        while let Some(&front) = window.front() {
            if front < cutoff {
                window.pop_front();
            } else {
                break;
            }
        }

        if window.len() >= MAX_NEW_PEERS_PER_SUBNET_PER_HOUR {
            return SybilAdmissionResult::Blocked {
                subnet,
                admitted_in_window: window.len(),
            };
        }

        window.push_back(now_unix);
        SybilAdmissionResult::Allowed
    }
}

impl Default for SybilGate {
    fn default() -> Self {
        Self::new()
    }
}

/// Minimum collateral (UCR base units) required for a peer to be admitted when
/// enforcement is active. Set to 0 explicitly in `KademliaTable::new()` for
/// backward compatibility — operators SHOULD use `KademliaTable::with_min_collateral`
/// with this value (or `MIN_COLLATERAL_UCR` from `kademlia.rs`) to enable sybil protection.
pub const MIN_ADMISSION_COLLATERAL_UCR: u128 = 1;

/// Result of a collateral admission check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CollateralAdmissionResult {
    Admitted,
    InsufficientCollateral { required: u128, provided: u128 },
}

/// Check whether a peer meets the minimum collateral requirement for admission.
///
/// Returns `Admitted` when `collateral_locked_ucr >= min_collateral_ucr`.
/// Returns `InsufficientCollateral` otherwise.
///
/// When `min_collateral_ucr == 0` (default), all peers are admitted regardless
/// of their collateral balance — this preserves backward compatibility.
pub fn check_collateral_admission(
    collateral_locked_ucr: u128,
    min_collateral_ucr: u128,
) -> CollateralAdmissionResult {
    if collateral_locked_ucr >= min_collateral_ucr {
        CollateralAdmissionResult::Admitted
    } else {
        CollateralAdmissionResult::InsufficientCollateral {
            required: min_collateral_ucr,
            provided: collateral_locked_ucr,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_first_peer_from_subnet_allowed() {
        let mut gate = SybilGate::new();
        let result = gate.check_and_record("1.2.3.4:8080", 1_000);
        assert_eq!(result, SybilAdmissionResult::Allowed);
    }

    #[test]
    fn test_sixth_peer_from_same_subnet_blocked() {
        let mut gate = SybilGate::new();
        let now = 1_000u64;
        for i in 0..MAX_NEW_PEERS_PER_SUBNET_PER_HOUR {
            let addr = format!("1.2.3.{}:9000", i + 1);
            let r = gate.check_and_record(&addr, now);
            assert_eq!(r, SybilAdmissionResult::Allowed, "peer {} should be allowed", i + 1);
        }
        // 6th peer (same /24) must be blocked.
        let r = gate.check_and_record("1.2.3.100:9000", now);
        match r {
            SybilAdmissionResult::Blocked { subnet, admitted_in_window } => {
                assert_eq!(subnet, "1.2.3");
                assert_eq!(admitted_in_window, MAX_NEW_PEERS_PER_SUBNET_PER_HOUR);
            }
            SybilAdmissionResult::Allowed => panic!("sixth peer should be blocked"),
        }
    }

    #[test]
    fn test_different_subnets_independent() {
        let mut gate = SybilGate::new();
        let now = 2_000u64;
        // Fill up 1.2.3.x subnet.
        for i in 0..MAX_NEW_PEERS_PER_SUBNET_PER_HOUR {
            gate.check_and_record(&format!("1.2.3.{}:80", i + 1), now);
        }
        // 1.2.4.x is a different subnet — must still be allowed.
        let r = gate.check_and_record("1.2.4.1:80", now);
        assert_eq!(r, SybilAdmissionResult::Allowed);
    }

    #[test]
    fn test_window_slides_and_unblocks() {
        let mut gate = SybilGate::new();
        let t0 = 10_000u64;
        // Fill the subnet at t0.
        for i in 0..MAX_NEW_PEERS_PER_SUBNET_PER_HOUR {
            gate.check_and_record(&format!("5.6.7.{}:80", i + 1), t0);
        }
        // 6th peer at t0 is blocked.
        assert!(matches!(
            gate.check_and_record("5.6.7.99:80", t0),
            SybilAdmissionResult::Blocked { .. }
        ));
        // After SYBIL_WINDOW_SECS + 1 seconds the window has slid; all old entries evicted.
        let t1 = t0 + SYBIL_WINDOW_SECS + 1;
        let r = gate.check_and_record("5.6.7.99:80", t1);
        assert_eq!(r, SybilAdmissionResult::Allowed, "window should have slid");
    }

    #[test]
    fn test_subnet_prefix_ipv4() {
        use crate::net_utils::subnet_prefix_str;
        assert_eq!(subnet_prefix_str("192.168.1.5:443"), Some("192.168.1".into()));
        assert_eq!(subnet_prefix_str("10.0.0.1:0"), Some("10.0.0".into()));
    }

    #[test]
    fn collateral_admission_zero_min_always_admits() {
        // Explicit 0 minimum (backward-compat override) always admits regardless of balance.
        let r = check_collateral_admission(0, 0);
        assert_eq!(r, CollateralAdmissionResult::Admitted);
        // MIN_ADMISSION_COLLATERAL_UCR = 1; a peer with 0 collateral is rejected.
        let r2 = check_collateral_admission(0, MIN_ADMISSION_COLLATERAL_UCR);
        assert_eq!(
            r2,
            CollateralAdmissionResult::InsufficientCollateral {
                required: MIN_ADMISSION_COLLATERAL_UCR,
                provided: 0,
            }
        );
        // A peer with exactly 1 UCR meets the minimum.
        let r3 = check_collateral_admission(MIN_ADMISSION_COLLATERAL_UCR, MIN_ADMISSION_COLLATERAL_UCR);
        assert_eq!(r3, CollateralAdmissionResult::Admitted);
    }

    #[test]
    fn collateral_admission_below_min_rejected() {
        let r = check_collateral_admission(500, 1_000);
        assert_eq!(
            r,
            CollateralAdmissionResult::InsufficientCollateral { required: 1_000, provided: 500 }
        );
    }

    #[test]
    fn collateral_admission_exact_min_admitted() {
        let r = check_collateral_admission(1_000, 1_000);
        assert_eq!(r, CollateralAdmissionResult::Admitted);
    }
}
