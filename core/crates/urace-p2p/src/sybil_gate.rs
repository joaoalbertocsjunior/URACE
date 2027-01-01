//! M25 — Sybil admission gate: rate-limit new peer admissions per /24 subnet.
//!
//! Collateral enforcement (`check_and_record_collateral`) combines the sliding-window
//! rate limit with a minimum staked-UCR requirement, making sybil attacks economically
//! costly even without cross-node coordination.
//!
//! Known limitation: enforcement is per-node only. Cross-node distributed sybil
//! requires a DHT-backed shared admission registry (deferred — needs live network).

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
    Blocked {
        subnet: String,
        admitted_in_window: usize,
    },
    /// Peer was rejected because its staked collateral is below the minimum.
    InsufficientCollateral {
        required: u128,
        provided: u128,
    },
}

impl SybilGate {
    pub fn new() -> Self {
        SybilGate {
            admissions: HashMap::new(),
        }
    }

    /// Combined collateral + sliding-window gate.
    ///
    /// Checks collateral first (no state mutation on failure), then the rate limit.
    /// When `min_collateral_ucr == 0` the collateral check is skipped (backward compat).
    pub fn check_and_record_collateral(
        &mut self,
        peer_addr: &str,
        now_unix: u64,
        collateral_locked_ucr: u128,
        min_collateral_ucr: u128,
    ) -> SybilAdmissionResult {
        if min_collateral_ucr > 0 {
            match check_collateral_admission(collateral_locked_ucr, min_collateral_ucr) {
                CollateralAdmissionResult::InsufficientCollateral { required, provided } => {
                    return SybilAdmissionResult::InsufficientCollateral { required, provided };
                }
                CollateralAdmissionResult::Admitted => {}
            }
        }
        self.check_and_record(peer_addr, now_unix)
    }

    /// Collateral check only — no subnet rate-limit state mutation.
    ///
    /// Use for already-admitted peers reconnecting: they have proven collateral,
    /// so consuming subnet quota on reconnect would penalise honest participants.
    pub fn check_collateral_only(
        &self,
        collateral_locked_ucr: u128,
        min_collateral_ucr: u128,
    ) -> SybilAdmissionResult {
        if min_collateral_ucr > 0 {
            match check_collateral_admission(collateral_locked_ucr, min_collateral_ucr) {
                CollateralAdmissionResult::InsufficientCollateral { required, provided } => {
                    return SybilAdmissionResult::InsufficientCollateral { required, provided };
                }
                CollateralAdmissionResult::Admitted => {}
            }
        }
        SybilAdmissionResult::Allowed
    }

    /// Sliding-window gate: allow up to MAX_NEW_PEERS_PER_SUBNET_PER_HOUR per subnet per hour.
    pub fn check_and_record(&mut self, peer_addr: &str, now_unix: u64) -> SybilAdmissionResult {
        self.check_and_record_with_cap(peer_addr, now_unix, MAX_NEW_PEERS_PER_SUBNET_PER_HOUR)
    }

    /// H14 — Sliding-window gate with a caller-supplied `cap`.
    ///
    /// Callers that know the rail's `EconomyScope` pass
    /// `urace-economics::scope_policy::subnet_admission_window_cap(scope)` so
    /// Required (default 3) is stricter than MetaOnly (default 10) without
    /// each crate duplicating the scope matrix.
    pub fn check_and_record_with_cap(
        &mut self,
        peer_addr: &str,
        now_unix: u64,
        cap: usize,
    ) -> SybilAdmissionResult {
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

        if window.len() >= cap {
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

/// Minimum collateral (UCR base units) required for a peer to be admitted.
///
/// Used by `check_and_record_collateral()` and `KademliaTable::with_min_collateral()`.
/// The `P2PService` uses `kademlia::MIN_COLLATERAL_UCR` (1 000 UCR) for its routing
/// table; this constant is the absolute floor for the sybil gate.
///
/// Set to 0.01 UCR (1_000_000 base units). Recalibrate to a USD-equivalent
/// fraction once USDC denomination lands in urace-economics.
pub const MIN_ADMISSION_COLLATERAL_UCR: u128 = 1_000_000;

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
            assert_eq!(
                r,
                SybilAdmissionResult::Allowed,
                "peer {} should be allowed",
                i + 1
            );
        }
        // 6th peer (same /24) must be blocked.
        let r = gate.check_and_record("1.2.3.100:9000", now);
        match r {
            SybilAdmissionResult::Blocked {
                subnet,
                admitted_in_window,
            } => {
                assert_eq!(subnet, "1.2.3");
                assert_eq!(admitted_in_window, MAX_NEW_PEERS_PER_SUBNET_PER_HOUR);
            }
            SybilAdmissionResult::Allowed => panic!("sixth peer should be blocked"),
            SybilAdmissionResult::InsufficientCollateral { .. } => {
                panic!("unexpected collateral rejection")
            }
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
        assert_eq!(
            subnet_prefix_str("192.168.1.5:443"),
            Some("192.168.1".into())
        );
        assert_eq!(subnet_prefix_str("10.0.0.1:0"), Some("10.0.0".into()));
    }

    #[test]
    fn h14_scoped_cap_stricter_blocks_sooner() {
        let mut gate = SybilGate::new();
        let now = 1_000u64;
        // Required-rail cap = 3: first three admitted, fourth blocked.
        assert_eq!(
            gate.check_and_record_with_cap("5.5.5.1:1", now, 3),
            SybilAdmissionResult::Allowed
        );
        assert_eq!(
            gate.check_and_record_with_cap("5.5.5.2:1", now, 3),
            SybilAdmissionResult::Allowed
        );
        assert_eq!(
            gate.check_and_record_with_cap("5.5.5.3:1", now, 3),
            SybilAdmissionResult::Allowed
        );
        assert!(matches!(
            gate.check_and_record_with_cap("5.5.5.4:1", now, 3),
            SybilAdmissionResult::Blocked { .. }
        ));
    }

    #[test]
    fn collateral_admission_zero_min_always_admits() {
        // Explicit 0 minimum (backward-compat override) always admits regardless of balance.
        let r = check_collateral_admission(0, 0);
        assert_eq!(r, CollateralAdmissionResult::Admitted);
        // MIN_ADMISSION_COLLATERAL_UCR = 1_000_000; a peer with 0 collateral is rejected.
        let r2 = check_collateral_admission(0, MIN_ADMISSION_COLLATERAL_UCR);
        assert_eq!(
            r2,
            CollateralAdmissionResult::InsufficientCollateral {
                required: MIN_ADMISSION_COLLATERAL_UCR,
                provided: 0,
            }
        );
        // A peer with exactly 1 UCR meets the minimum.
        let r3 =
            check_collateral_admission(MIN_ADMISSION_COLLATERAL_UCR, MIN_ADMISSION_COLLATERAL_UCR);
        assert_eq!(r3, CollateralAdmissionResult::Admitted);
    }

    #[test]
    fn collateral_admission_below_min_rejected() {
        let r = check_collateral_admission(500, 1_000);
        assert_eq!(
            r,
            CollateralAdmissionResult::InsufficientCollateral {
                required: 1_000,
                provided: 500
            }
        );
    }

    #[test]
    fn collateral_admission_exact_min_admitted() {
        let r = check_collateral_admission(1_000, 1_000);
        assert_eq!(r, CollateralAdmissionResult::Admitted);
    }

    // ── check_collateral_only tests ───────────────────────────────────────────

    #[test]
    fn check_collateral_only_bypasses_rate_limit() {
        let gate = SybilGate::new();
        // No rate-limit state mutated — repeated calls for the same subnet always pass.
        for _ in 0..20 {
            let r = gate.check_collateral_only(2_000_000, MIN_ADMISSION_COLLATERAL_UCR);
            assert_eq!(r, SybilAdmissionResult::Allowed);
        }
    }

    #[test]
    fn check_collateral_only_rejects_insufficient_collateral() {
        let gate = SybilGate::new();
        let r = gate.check_collateral_only(0, MIN_ADMISSION_COLLATERAL_UCR);
        assert!(matches!(
            r,
            SybilAdmissionResult::InsufficientCollateral { .. }
        ));
    }

    // ── check_and_record_collateral tests ──────────────────────────────────────

    #[test]
    fn combined_gate_zero_min_collateral_skips_collateral_check() {
        let mut gate = SybilGate::new();
        // min=0 → collateral check skipped, only rate-limit applies
        let r = gate.check_and_record_collateral("1.2.3.4:9000", 1_000, 0, 0);
        assert_eq!(r, SybilAdmissionResult::Allowed);
    }

    #[test]
    fn combined_gate_insufficient_collateral_rejected_before_rate_limit() {
        let mut gate = SybilGate::new();
        let r = gate.check_and_record_collateral("1.2.3.4:9000", 1_000, 0, 1_000);
        assert_eq!(
            r,
            SybilAdmissionResult::InsufficientCollateral {
                required: 1_000,
                provided: 0
            }
        );
        // Rate-limit state must NOT have advanced (no admission recorded)
        // A fresh gate should still allow via check_and_record
        assert_eq!(
            gate.check_and_record("1.2.3.4:9000", 1_000),
            SybilAdmissionResult::Allowed
        );
    }

    #[test]
    fn combined_gate_sufficient_collateral_then_rate_limit_applied() {
        let mut gate = SybilGate::new();
        let now = 1_000u64;
        // Fill the subnet up to the limit with collateral-passing peers
        for i in 0..MAX_NEW_PEERS_PER_SUBNET_PER_HOUR {
            let addr = format!("9.8.7.{}:80", i + 1);
            let r = gate.check_and_record_collateral(&addr, now, 2_000, 1_000);
            assert_eq!(
                r,
                SybilAdmissionResult::Allowed,
                "peer {} should pass",
                i + 1
            );
        }
        // Next peer has sufficient collateral but subnet is full
        let r = gate.check_and_record_collateral("9.8.7.99:80", now, 2_000, 1_000);
        assert!(
            matches!(r, SybilAdmissionResult::Blocked { .. }),
            "rate-limit must still apply after collateral check passes"
        );
    }

    /// SCEN-2 (Wave 12 — TST-ADV): Sybil flood must be rate-limited.
    ///
    /// An adversary admits 5 peers from the same /24 subnet (the maximum allowed
    /// per hour), then verifies that the 6th peer from the same subnet is blocked.
    /// This mirrors the scenario where a sybil attacker spins up many VMs in the
    /// same hosting /24 to flood the DHT.
    ///
    /// Note: SCEN-2 is placed here (urace-p2p::sybil_gate) rather than in
    /// urace-authority::adversarial_tests because urace-p2p cannot be a
    /// dev-dependency of urace-authority without creating a dependency cycle
    /// (urace-p2p depends on urace-authority at compile time).
    #[test]
    fn scen_2_sybil_peer_flood_rate_limited() {
        let mut gate = SybilGate::new();
        let now = 50_000u64;

        // Admit 5 peers from the same /24 subnet (all within window, all allowed).
        for i in 0..MAX_NEW_PEERS_PER_SUBNET_PER_HOUR {
            let addr = format!("192.168.42.{}:7000", i + 1);
            let r = gate.check_and_record(&addr, now);
            assert_eq!(
                r,
                SybilAdmissionResult::Allowed,
                "SCEN-2: peer {} from same subnet should be allowed (under limit), got {r:?}",
                i + 1
            );
        }

        // 6th peer from the same /24 subnet must be rejected.
        let sixth = gate.check_and_record("192.168.42.200:7000", now);
        assert!(
            matches!(sixth, SybilAdmissionResult::Blocked { .. }),
            "SCEN-2: 6th peer from same /24 subnet must be blocked (sybil flood), got {sixth:?}"
        );
    }
}
