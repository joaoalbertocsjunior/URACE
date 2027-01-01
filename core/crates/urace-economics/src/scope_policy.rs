//! H12 — Per-scope slash, admission, and dampening thresholds.
//!
//! Single pure-policy table of scope-aware tunables. Three axes are
//! exposed so cross-cutting guards (`cartel_guard`, `sybil_gate`,
//! `vote_dampening`) can pick the right number without each crate
//! duplicating the matrix:
//!
//!   - `slash_rate_bps(scope)`: cartel/wrong-grade slash as basis
//!     points of staked collateral. Required = 5_000 (50%) — real
//!     skin-in-game. MetaOnly = 0 — no UCR collateral to seize; the
//!     free-rail penalty is rep-meta decay, applied by the caller
//!     through `ConsumptionRepLedger`.
//!
//!   - `subnet_admission_window_cap(scope)`: max new peers allowed
//!     from a single /24 subnet per sliding hour-window. Required is
//!     stricter (3) because sybil admission to the paid rail has real
//!     reward; MetaOnly is looser (10) because the free rail is
//!     already starved by the slot scarcity gate.
//!
//!   - `vote_dampening_cluster_cap_bps(scope)`: hard cap on a single
//!     collusion-cluster's share of effective vote weight. Required
//!     is 2_000 (20%) — paid-rail votes bind real funds; MetaOnly is
//!     3_000 (30%) — free-rail governance is advisory, so a slightly
//!     larger cluster can still carry a proposal under rep-meta.
//!
//! Pure-policy: no state, no I/O. Callers read these values at the
//! guard boundary.

use urace_types::EconomyScope;

/// Default basis-point slash rate on a Required-rail cartel finding.
pub const REQUIRED_SLASH_BPS: u32 = 5_000;

/// Default basis-point slash rate on a MetaOnly-rail cartel finding
/// (there is no UCR stake to slash — rep-meta decay is the penalty).
pub const META_ONLY_SLASH_BPS: u32 = 0;

/// Subnet admission cap per sliding hour-window for Required rail.
pub const REQUIRED_SUBNET_CAP: usize = 3;

/// Subnet admission cap per sliding hour-window for MetaOnly rail.
pub const META_ONLY_SUBNET_CAP: usize = 10;

/// Vote-dampening cluster cap (basis points) for Required rail.
pub const REQUIRED_CLUSTER_CAP_BPS: u32 = 2_000;

/// Vote-dampening cluster cap (basis points) for MetaOnly rail.
pub const META_ONLY_CLUSTER_CAP_BPS: u32 = 3_000;

/// Per-scope slash rate in basis points.
pub fn slash_rate_bps(scope: EconomyScope) -> u32 {
    match scope {
        EconomyScope::Required => REQUIRED_SLASH_BPS,
        EconomyScope::MetaOnly => META_ONLY_SLASH_BPS,
    }
}

/// Apply the per-scope slash rate to `staked_units`, returning the
/// amount that would be seized.
pub fn apply_slash_rate(scope: EconomyScope, staked_units: u64) -> u64 {
    let bps = slash_rate_bps(scope) as u64;
    staked_units.saturating_mul(bps) / 10_000
}

/// Per-scope subnet admission cap (sliding hour window).
pub fn subnet_admission_window_cap(scope: EconomyScope) -> usize {
    match scope {
        EconomyScope::Required => REQUIRED_SUBNET_CAP,
        EconomyScope::MetaOnly => META_ONLY_SUBNET_CAP,
    }
}

/// Per-scope vote-dampening cluster cap (basis points).
pub fn vote_dampening_cluster_cap_bps(scope: EconomyScope) -> u32 {
    match scope {
        EconomyScope::Required => REQUIRED_CLUSTER_CAP_BPS,
        EconomyScope::MetaOnly => META_ONLY_CLUSTER_CAP_BPS,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn h12_required_slash_is_fifty_pct() {
        assert_eq!(slash_rate_bps(EconomyScope::Required), 5_000);
        assert_eq!(apply_slash_rate(EconomyScope::Required, 1_000_000), 500_000);
    }

    #[test]
    fn h12_meta_slash_is_zero() {
        assert_eq!(slash_rate_bps(EconomyScope::MetaOnly), 0);
        assert_eq!(apply_slash_rate(EconomyScope::MetaOnly, 1_000_000), 0);
    }

    #[test]
    fn h12_slash_zero_stake_is_zero() {
        assert_eq!(apply_slash_rate(EconomyScope::Required, 0), 0);
    }

    #[test]
    fn h12_subnet_caps_split_by_scope() {
        assert_eq!(subnet_admission_window_cap(EconomyScope::Required), 3);
        assert_eq!(subnet_admission_window_cap(EconomyScope::MetaOnly), 10);
    }

    #[test]
    fn h12_required_subnet_cap_stricter_than_meta() {
        assert!(
            subnet_admission_window_cap(EconomyScope::Required)
                < subnet_admission_window_cap(EconomyScope::MetaOnly)
        );
    }

    #[test]
    fn h12_cluster_caps_split_by_scope() {
        assert_eq!(
            vote_dampening_cluster_cap_bps(EconomyScope::Required),
            2_000
        );
        assert_eq!(
            vote_dampening_cluster_cap_bps(EconomyScope::MetaOnly),
            3_000
        );
    }

    #[test]
    fn h12_required_cluster_cap_stricter_than_meta() {
        assert!(
            vote_dampening_cluster_cap_bps(EconomyScope::Required)
                < vote_dampening_cluster_cap_bps(EconomyScope::MetaOnly)
        );
    }

    #[test]
    fn h12_apply_slash_saturates_on_u64_max() {
        // 5_000 bps × u64::MAX would overflow without saturating_mul.
        // saturating_mul clamps to u64::MAX; /10_000 is the final floor.
        let out = apply_slash_rate(EconomyScope::Required, u64::MAX);
        assert_eq!(out, u64::MAX / 10_000);
    }
}
