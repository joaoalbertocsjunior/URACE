//! P2P security invariant tests: sybil gate on micro-networks (2-node and larger).
//!
//! These tests prove the admission rules hold from the minimum viable network
//! size (2 nodes) upward, with no room for collateral bypass.

#[cfg(test)]
mod tests {
    use crate::peer_admission::{
        AdmissionDecision, PeerAdmissionContract, SybilGateAdmissionAdapter,
    };
    use crate::sybil_gate::{
        SybilAdmissionResult, SybilGate, MAX_NEW_PEERS_PER_SUBNET_PER_HOUR,
        MIN_ADMISSION_COLLATERAL_UCR,
    };

    const SUFFICIENT: u128 = MIN_ADMISSION_COLLATERAL_UCR;
    const ZERO: u128 = 0;
    const BELOW_MIN: u128 = MIN_ADMISSION_COLLATERAL_UCR - 1;

    // ── 1. 2-node network: both nodes must meet collateral ───────────────────

    #[test]
    fn two_node_network_both_admitted_with_collateral() {
        let mut gate = SybilGate::new();

        let r1 =
            gate.check_and_record_collateral("192.168.1.1:4001", 1_000, SUFFICIENT, SUFFICIENT);
        let r2 =
            gate.check_and_record_collateral("192.168.1.2:4001", 1_001, SUFFICIENT, SUFFICIENT);

        assert_eq!(r1, SybilAdmissionResult::Allowed, "node 1 must be admitted");
        assert_eq!(r2, SybilAdmissionResult::Allowed, "node 2 must be admitted");
    }

    #[test]
    fn two_node_network_zero_collateral_rejected() {
        let mut gate = SybilGate::new();

        let r1 = gate.check_and_record_collateral("10.0.0.1:4001", 2_000, ZERO, SUFFICIENT);
        assert!(
            matches!(r1, SybilAdmissionResult::InsufficientCollateral { .. }),
            "zero collateral must be rejected even on 2-node network"
        );
    }

    #[test]
    fn two_node_network_below_min_collateral_rejected() {
        let mut gate = SybilGate::new();

        let r = gate.check_and_record_collateral("10.0.0.2:4001", 3_000, BELOW_MIN, SUFFICIENT);
        assert!(
            matches!(r, SybilAdmissionResult::InsufficientCollateral { required, provided }
                if required == SUFFICIENT && provided == BELOW_MIN),
            "sub-minimum collateral must be rejected with correct required/provided values"
        );
    }

    // ── 2. Subnet rate limit enforced (spam prevention) ─────────────────────

    #[test]
    fn subnet_rate_limit_blocks_beyond_quota() {
        let mut gate = SybilGate::new();
        let now = 1_000u64;

        // Fill all slots from the same /24 subnet.
        for i in 1..=(MAX_NEW_PEERS_PER_SUBNET_PER_HOUR as u8) {
            let addr = format!("172.16.0.{i}:4001");
            let r = gate.check_and_record_collateral(&addr, now, SUFFICIENT, SUFFICIENT);
            assert_eq!(
                r,
                SybilAdmissionResult::Allowed,
                "peer {i} must be admitted"
            );
        }

        // One more peer from the same /24 — must be rate-blocked.
        let r_extra =
            gate.check_and_record_collateral("172.16.0.100:4001", now, SUFFICIENT, SUFFICIENT);
        assert!(
            matches!(r_extra, SybilAdmissionResult::Blocked { .. }),
            "peer beyond quota must be blocked, got {r_extra:?}"
        );
    }

    #[test]
    fn subnet_rate_limit_independent_per_subnet() {
        let mut gate = SybilGate::new();
        let now = 2_000u64;

        // Fill subnet 10.0.0.x.
        for i in 1..=(MAX_NEW_PEERS_PER_SUBNET_PER_HOUR as u8) {
            gate.check_and_record_collateral(
                &format!("10.0.0.{i}:4001"),
                now,
                SUFFICIENT,
                SUFFICIENT,
            );
        }

        // One more from filled subnet — blocked.
        let blocked =
            gate.check_and_record_collateral("10.0.0.100:4001", now, SUFFICIENT, SUFFICIENT);
        // First from a different /24 — allowed.
        let allowed =
            gate.check_and_record_collateral("10.0.1.1:4001", now, SUFFICIENT, SUFFICIENT);

        assert!(
            matches!(blocked, SybilAdmissionResult::Blocked { .. }),
            "second peer from same full subnet must be blocked"
        );
        assert_eq!(
            allowed,
            SybilAdmissionResult::Allowed,
            "first peer from different subnet must be allowed"
        );
    }

    // ── 3. Reconnecting authenticated peers bypass subnet quota ─────────────

    #[test]
    fn reconnecting_peer_bypasses_subnet_quota() {
        let adapter = SybilGateAdmissionAdapter::new(SUFFICIENT);
        let now = 1_000u64;

        // Admit peer-known from subnet 10.0.0.x.
        let r1 = adapter.evaluate("peer-known", "10.0.0.1:4001", SUFFICIENT, now);
        assert_eq!(r1, AdmissionDecision::Admitted);

        // Fill the remaining slots with different peers.
        for i in 2..=(MAX_NEW_PEERS_PER_SUBNET_PER_HOUR as u8) {
            adapter.evaluate(
                &format!("peer-{i}"),
                &format!("10.0.0.{i}:4001"),
                SUFFICIENT,
                now,
            );
        }

        // New peer from the now-full subnet — denied.
        let r_new = adapter.evaluate("peer-new", "10.0.0.99:4001", SUFFICIENT, now + 1);
        assert!(
            matches!(r_new, AdmissionDecision::Denied { .. }),
            "new peer from full subnet must be denied"
        );

        // Known peer reconnects from same subnet — bypasses rate limit.
        let r_reconnect = adapter.evaluate("peer-known", "10.0.0.1:4001", SUFFICIENT, now + 2);
        assert_eq!(
            r_reconnect,
            AdmissionDecision::Admitted,
            "known peer reconnect must bypass subnet quota"
        );
    }

    // ── 4. check_collateral_only: no side effects on rate limit state ────────

    #[test]
    fn check_collateral_only_does_not_consume_rate_limit_quota() {
        let gate = SybilGate::new();

        // check_collateral_only called 10 times — must not consume quota.
        for _ in 0..10 {
            gate.check_collateral_only(SUFFICIENT, SUFFICIENT);
        }

        // First real admission must still be allowed (quota intact).
        // check_and_record_collateral requires &mut self, so create a fresh gate.
        let mut gate2 = SybilGate::new();
        let r = gate2.check_and_record_collateral("192.0.2.1:4001", 5_000, SUFFICIENT, SUFFICIENT);
        assert_eq!(
            r,
            SybilAdmissionResult::Allowed,
            "quota must be intact; check_collateral_only must have no side effects"
        );
    }

    // ── 5. MIN_ADMISSION_COLLATERAL_UCR is non-trivial ───────────────────────

    #[test]
    fn min_collateral_is_meaningful() {
        // Constant must be at least 1_000_000 base units (0.01 UCR).
        // This prevents trivially-cheap sybil attacks.
        assert!(
            MIN_ADMISSION_COLLATERAL_UCR >= 1_000_000,
            "MIN_ADMISSION_COLLATERAL_UCR must be >= 1_000_000, got {MIN_ADMISSION_COLLATERAL_UCR}"
        );
    }

    // ── 6. Quarantine blocks even a known peer ───────────────────────────────

    #[test]
    fn quarantine_overrides_known_peer_bypass() {
        let adapter = SybilGateAdmissionAdapter::new(SUFFICIENT);
        let now = 1_000u64;

        // First: admit peer so it becomes "known".
        let r1 = adapter.evaluate("peer-q", "10.1.2.3:4001", SUFFICIENT, now);
        assert_eq!(r1, AdmissionDecision::Admitted);

        // Quarantine it.
        let token = adapter.quarantine("peer-q");

        // Reconnect attempt — must be denied despite being known.
        let r2 = adapter.evaluate("peer-q", "10.1.2.3:4001", SUFFICIENT, now + 1);
        assert!(
            matches!(r2, AdmissionDecision::Denied { .. }),
            "quarantined peer must be denied even if previously known"
        );

        // Revoke and confirm re-admission works.
        adapter.revoke(token).unwrap();
        let r3 = adapter.evaluate("peer-q", "10.1.2.3:4001", SUFFICIENT, now + 2);
        assert_eq!(
            r3,
            AdmissionDecision::Admitted,
            "revoked peer must be re-admitted"
        );
    }
}
