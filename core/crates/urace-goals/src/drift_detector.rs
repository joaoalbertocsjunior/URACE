//! `drift_detector` — Glue #8. Hashes the realized scope of an executed plan
//! against the anchor carried by its [`PlanContext`] and produces a verdict
//! consumed by the authority mid-run gate and the audit journal post-run.
//!
//! # Invariant chain
//!
//! * Anchor is captured at plan creation as
//!   [`PlanContext::intent_anchor::permitted_capabilities`] and
//!   [`PlanContext::scope_dimension`]. Upper bounds derive from
//!   [`ScopeDimension::upper_bounds`] saturating addition.
//! * Realized scope is observed by the executor at or after dispatch and MUST
//!   stay within anchor envelope. Anything outside is drift.
//! * Drift is a bit vector (cap-overflow count + v/h axis overflow) plus a
//!   pair of canonical-byte digests; the verdict is a strict function of the
//!   bit vector and the configured thresholds.
//! * Fail-closed: validation error, threshold inversion, or any capability
//!   outside the anchor set → `Block`.
//!
//! # Determinism
//!
//! * Canonical byte format — length-prefixed, sorted members — mirrors
//!   [`PlanContext::canonical_bytes`].
//! * No wall clock, no `HashMap`, no float; thresholds are u16 bps.
//! * Digest is SHA-256 → 32-byte array → lowercase hex for audit lookup.

use std::collections::BTreeSet;
use std::fmt;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use urace_economics::DriftBondOutcome;

use crate::plan_context::PlanContext;

/// Canonical bytes format version for the realized-scope serialization.
pub const REALIZED_SCOPE_VERSION: u32 = 1;

/// Max observed-capability count per realized scope.
pub const MAX_REALIZED_CAPABILITIES: usize = 128;

/// Max per-capability byte length.
pub const MAX_CAPABILITY_LEN: usize = 64;

/// Count of scope-dimension axes that contribute to the drift denominator.
/// Kept in sync with [`axis_overflow_count`] and [`ScopeDimension`].
pub const SCOPE_AXIS_COUNT: u32 = 2;

/// Verdict produced by the detector. Monotonic in severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum DriftVerdict {
    /// Realized scope is subset of anchor envelope within thresholds. Allow.
    Clean,
    /// Minor drift: below `block_threshold_bps`, at or above `warn_threshold_bps`.
    /// Allow with audit flag.
    Warn,
    /// Drift at or above `block_threshold_bps`, OR unparseable input, OR any
    /// capability-set membership violation. Deny.
    Block,
}

impl DriftVerdict {
    pub const fn rank(self) -> u8 {
        match self {
            DriftVerdict::Clean => 0,
            DriftVerdict::Warn => 1,
            DriftVerdict::Block => 2,
        }
    }
}

impl fmt::Display for DriftVerdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DriftVerdict::Clean => f.write_str("clean"),
            DriftVerdict::Warn => f.write_str("warn"),
            DriftVerdict::Block => f.write_str("block"),
        }
    }
}

/// Deterministic configuration. All fields are u16 bps or u8 counts. No
/// floats, no wall clock, no RNG.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DriftConfig {
    /// Drift at or above this bps raises verdict to at least `Warn`.
    pub warn_threshold_bps: u16,
    /// Drift at or above this bps forces `Block`. Must be ≥ warn.
    pub block_threshold_bps: u16,
    /// Capability-overflow count at or above this forces `Block` regardless
    /// of bps. `1` means any capability outside the anchor blocks.
    pub capability_overflow_block_count: u8,
}

impl Default for DriftConfig {
    /// Conservative defaults. Warn ≥ 500 bps (5%). Block ≥ 2000 bps (20%).
    /// Block on any capability overflow (count ≥ 1).
    fn default() -> Self {
        Self {
            warn_threshold_bps: 500,
            block_threshold_bps: 2_000,
            capability_overflow_block_count: 1,
        }
    }
}

impl DriftConfig {
    pub fn validated(self) -> Result<Self, DriftError> {
        if self.warn_threshold_bps > self.block_threshold_bps {
            return Err(DriftError::ThresholdsInverted);
        }
        if self.block_threshold_bps > 10_000 {
            return Err(DriftError::ThresholdOverflow);
        }
        Ok(self)
    }
}

/// Observed scope at or after dispatch. Construct via [`RealizedScope::new`]
/// so dedup + bounds + charset are enforced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct RealizedScope {
    pub version: u32,
    /// Observed capability IDs (sorted, deduplicated, bounded charset).
    pub capabilities: Vec<String>,
    /// Observed vertical dimension. Compared against anchor
    /// [`ScopeDimension::upper_bounds`] `.0`.
    pub vertical: u32,
    /// Observed horizontal dimension. Compared against anchor
    /// [`ScopeDimension::upper_bounds`] `.1`.
    pub horizontal: u32,
}

impl RealizedScope {
    pub fn new(
        mut capabilities: Vec<String>,
        vertical: u32,
        horizontal: u32,
    ) -> Result<Self, DriftError> {
        if capabilities.len() > MAX_REALIZED_CAPABILITIES {
            return Err(DriftError::TooManyCapabilities);
        }
        for c in &capabilities {
            if c.is_empty() || c.len() > MAX_CAPABILITY_LEN {
                return Err(DriftError::BadCapability);
            }
            if !c
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-')
            {
                return Err(DriftError::BadCapability);
            }
        }
        capabilities.sort();
        capabilities.dedup();
        Ok(Self {
            version: REALIZED_SCOPE_VERSION,
            capabilities,
            vertical,
            horizontal,
        })
    }

    /// Canonical bytes: `version ++ len(caps) ++ { len ++ bytes }* ++ vertical ++ horizontal`.
    pub fn canonical_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(32 + self.capabilities.len() * 32);
        out.extend_from_slice(&self.version.to_be_bytes());
        out.extend_from_slice(&(self.capabilities.len() as u32).to_be_bytes());
        for c in &self.capabilities {
            out.extend_from_slice(&(c.len() as u32).to_be_bytes());
            out.extend_from_slice(c.as_bytes());
        }
        out.extend_from_slice(&self.vertical.to_be_bytes());
        out.extend_from_slice(&self.horizontal.to_be_bytes());
        out
    }

    /// Lowercase hex of SHA-256(canonical_bytes). Audit-friendly.
    pub fn digest_hex(&self) -> String {
        let h = Sha256::digest(self.canonical_bytes());
        hex::encode(h)
    }
}

/// Report emitted by [`detect_drift`]. Deterministic given inputs; two
/// independent runs on the same anchor + realized scope + config yield
/// byte-identical reports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct DriftReport {
    pub anchor_digest: String,
    pub realized_digest: String,
    /// Realized capabilities NOT in anchor `permitted_capabilities`.
    pub capability_overflow_count: u32,
    /// `1` if realized vertical > anchor upper vertical; `0` otherwise.
    pub vertical_overflow: u32,
    /// `1` if realized horizontal > anchor upper horizontal; `0` otherwise.
    pub horizontal_overflow: u32,
    /// `drift_bps = overflow_total / denominator * 10_000`, saturating.
    pub drift_bps: u16,
    pub verdict: DriftVerdict,
}

/// Errors propagated from [`RealizedScope::new`] and [`DriftConfig::validated`].
/// Any error inside [`detect_drift`] folds to `DriftVerdict::Block`.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum DriftError {
    #[error("too many realized capabilities (> {})", MAX_REALIZED_CAPABILITIES)]
    TooManyCapabilities,
    #[error("bad capability (empty, too long, or invalid charset)")]
    BadCapability,
    #[error("drift config thresholds inverted (warn > block)")]
    ThresholdsInverted,
    #[error("drift threshold overflow (> 10000 bps)")]
    ThresholdOverflow,
}

/// Core detector. Deterministic, side-effect-free.
///
/// # Algorithm
///
/// 1. Validate `config`; validation error → verdict `Block`.
/// 2. Hash anchor + realized scopes canonically.
/// 3. For each realized capability test set-membership against
///    `anchor.intent_anchor.permitted_capabilities`. Any miss counts.
/// 4. Compare realized `vertical` vs anchor `scope_dimension.upper_bounds().0`;
///    one axis overflow bit. Same for `horizontal`.
/// 5. `denominator = realized.capabilities.len() + SCOPE_AXIS_COUNT`.
/// 6. `drift_bps = overflow_total * 10_000 / denominator`, saturating.
///    `0` when realized is empty.
/// 7. Classify via thresholds. Capability overflow count ≥ cfg forces `Block`.
pub fn detect_drift(
    anchor: &PlanContext,
    realized: &RealizedScope,
    config: DriftConfig,
) -> DriftReport {
    let config = match config.validated() {
        Ok(c) => c,
        Err(_) => {
            return DriftReport {
                anchor_digest: anchor_digest_hex(anchor),
                realized_digest: realized.digest_hex(),
                capability_overflow_count: 0,
                vertical_overflow: 0,
                horizontal_overflow: 0,
                drift_bps: 10_000,
                verdict: DriftVerdict::Block,
            };
        }
    };

    let anchor_caps: BTreeSet<&str> = anchor
        .intent_anchor
        .permitted_capabilities
        .iter()
        .map(|s| s.as_str())
        .collect();

    let capability_overflow_count: u32 = realized
        .capabilities
        .iter()
        .filter(|c| !anchor_caps.contains(c.as_str()))
        .count() as u32;

    let (upper_v, upper_h) = anchor.scope_dimension.upper_bounds();
    let vertical_overflow: u32 = if realized.vertical > upper_v { 1 } else { 0 };
    let horizontal_overflow: u32 = if realized.horizontal > upper_h { 1 } else { 0 };

    let axis_overflow = axis_overflow_count(vertical_overflow, horizontal_overflow);

    let denominator: u32 = (realized.capabilities.len() as u32).saturating_add(SCOPE_AXIS_COUNT);
    let overflow_total: u32 = capability_overflow_count.saturating_add(axis_overflow);

    let drift_bps: u16 = if denominator == 0 {
        0
    } else {
        let bps = overflow_total
            .saturating_mul(10_000)
            .saturating_div(denominator);
        bps.min(10_000) as u16
    };

    let verdict = classify(drift_bps, capability_overflow_count, config);

    DriftReport {
        anchor_digest: anchor_digest_hex(anchor),
        realized_digest: realized.digest_hex(),
        capability_overflow_count,
        vertical_overflow,
        horizontal_overflow,
        drift_bps,
        verdict,
    }
}

fn anchor_digest_hex(anchor: &PlanContext) -> String {
    let h = Sha256::digest(anchor.canonical_bytes());
    hex::encode(h)
}

fn axis_overflow_count(v: u32, h: u32) -> u32 {
    v.saturating_add(h)
}

fn classify(drift_bps: u16, cap_overflow: u32, cfg: DriftConfig) -> DriftVerdict {
    if cap_overflow >= cfg.capability_overflow_block_count as u32 {
        return DriftVerdict::Block;
    }
    if drift_bps >= cfg.block_threshold_bps {
        return DriftVerdict::Block;
    }
    if drift_bps >= cfg.warn_threshold_bps {
        return DriftVerdict::Warn;
    }
    DriftVerdict::Clean
}


// ── Bonded verdict surface (Drift #D) ────────────────────────────────────────

/// Reason a bonded verdict landed on [`BondedDriftVerdict::Block`]. The
/// reason is part of the HMAC-chained audit record consumed by Drift #F
/// (`drift_outcome_journal`) so downstream governance can distinguish a
/// hard-ceiling carve-out deny from a shortfall slash from an anchor-scope
/// capability overflow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum BondedBlockReason {
    /// Capability class is in [`urace_config::DriftGuardConfig::hard_ceiling_axes`];
    /// bond refused before economics evaluated.
    HardCeilingDeny,
    /// Drift at/above `deny_threshold_bps`; bond slashed per
    /// [`urace_config::SlashCurve`].
    Shortfall { drift_bps: u32, slash_units: u64 },
    /// Realized capability set contains an entry outside the anchor's
    /// `permitted_capabilities` — authority-scope violation detected during
    /// drift-detector pre-pass, independent of the bond outcome.
    CapabilityOverflow { count: u32 },
    /// Anchor's `drift_guard_digest` does not match the resolver's live
    /// digest. Fail-closed: refuse to resolve on stale config snapshot.
    GuardDigestMismatch,
    /// Anchor's `drift_market_digest` does not match the resolver's live
    /// digest. Fail-closed: refuse to resolve on stale market snapshot.
    MarketDigestMismatch,
    /// [`DriftConfig::validated`] rejected inputs.
    ConfigInvalid,
}

/// Bonded verdict surface emitted by [`detect_drift_bonded`]. Collapses the
/// drift-detector capability-scope verdict with the drift-economics
/// [`DriftBondOutcome`] into a single surface so callers (executor dispatch,
/// resolution journal, governance guard) don't branch twice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum BondedDriftVerdict {
    /// Zero drift, anchor-scope clean. Bond refunded in full.
    Clean,
    /// Drift inside warn band OR drift inside bond-covered band. Bond
    /// refunded (premium optionally deducted). Caller SHOULD record a Warn
    /// audit entry and surface to governance.
    Warn {
        drift_bps: u32,
        /// Premium deducted from the bond when the market covered drift.
        /// `0` when the verdict was Warn-only (no premium).
        premium_units: u64,
    },
    /// Drift outside bond coverage OR anchor-scope violation OR hard-ceiling
    /// carve-out. Execution MUST halt. `reason` carries the structured cause.
    Block { reason: BondedBlockReason },
}

impl BondedDriftVerdict {
    /// Monotonic severity rank so downstream consumers can `.max()` across
    /// several bonded verdicts (e.g., per-capability across a plan).
    pub const fn rank(&self) -> u8 {
        match self {
            BondedDriftVerdict::Clean => 0,
            BondedDriftVerdict::Warn { .. } => 1,
            BondedDriftVerdict::Block { .. } => 2,
        }
    }

    /// Project a bare [`DriftBondOutcome`] into the bonded verdict surface
    /// without consulting the anchor-scope report. Useful when the caller
    /// already enforced anchor scope separately.
    pub fn from_bond_outcome(outcome: &DriftBondOutcome) -> Self {
        match outcome {
            DriftBondOutcome::Admitted => BondedDriftVerdict::Clean,
            DriftBondOutcome::WarnOnly { drift_bps } => BondedDriftVerdict::Warn {
                drift_bps: *drift_bps,
                premium_units: 0,
            },
            DriftBondOutcome::BondCovered {
                drift_bps,
                premium_units,
            } => BondedDriftVerdict::Warn {
                drift_bps: *drift_bps,
                premium_units: *premium_units,
            },
            DriftBondOutcome::Shortfall {
                drift_bps,
                slash_units,
            } => BondedDriftVerdict::Block {
                reason: BondedBlockReason::Shortfall {
                    drift_bps: *drift_bps,
                    slash_units: *slash_units,
                },
            },
            DriftBondOutcome::HardCeilingDeny => BondedDriftVerdict::Block {
                reason: BondedBlockReason::HardCeilingDeny,
            },
        }
    }
}

/// Report produced by [`detect_drift_bonded`]. Carries both the scope-side
/// [`DriftReport`] (for the capability / axis telemetry) and the bonded
/// verdict (for authority/ledger/governance consumers). Deterministic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct BondedDriftReport {
    pub scope: DriftReport,
    pub verdict: BondedDriftVerdict,
}

/// Fused drift detector. Enforces anchor-scope capability closure FIRST
/// (authority boundary — a bond can never buy out of a capability the anchor
/// did not permit), then projects the [`DriftBondOutcome`] into the bonded
/// verdict. Anchor digest mismatches fail-close to a Block.
///
/// `live_guard_digest` / `live_market_digest` are supplied by the resolver;
/// `None` on either side bypasses that check (useful for callers that have
/// not yet opted into the digest snapshot).
pub fn detect_drift_bonded(
    anchor: &PlanContext,
    realized: &RealizedScope,
    outcome: &DriftBondOutcome,
    config: DriftConfig,
    live_guard_digest: Option<&[u8; 32]>,
    live_market_digest: Option<&[u8; 32]>,
) -> BondedDriftReport {
    let scope = detect_drift(anchor, realized, config);

    if let (Some(anchor_digest), Some(live)) = (anchor.drift_guard_digest.as_ref(), live_guard_digest)
    {
        if anchor_digest != live {
            return BondedDriftReport {
                scope,
                verdict: BondedDriftVerdict::Block {
                    reason: BondedBlockReason::GuardDigestMismatch,
                },
            };
        }
    }
    if let (Some(anchor_digest), Some(live)) =
        (anchor.drift_market_digest.as_ref(), live_market_digest)
    {
        if anchor_digest != live {
            return BondedDriftReport {
                scope,
                verdict: BondedDriftVerdict::Block {
                    reason: BondedBlockReason::MarketDigestMismatch,
                },
            };
        }
    }

    if scope.verdict == DriftVerdict::Block {
        let reason = if scope.capability_overflow_count > 0 {
            BondedBlockReason::CapabilityOverflow {
                count: scope.capability_overflow_count,
            }
        } else if scope.drift_bps >= 10_000 && config.validated().is_err() {
            BondedBlockReason::ConfigInvalid
        } else {
            // axis overflow bumped scope to Block: project via the bond outcome
            // so the verdict still carries bond-economics context.
            return BondedDriftReport {
                scope,
                verdict: BondedDriftVerdict::from_bond_outcome(outcome),
            };
        };
        return BondedDriftReport {
            scope,
            verdict: BondedDriftVerdict::Block { reason },
        };
    }

    BondedDriftReport {
        scope,
        verdict: BondedDriftVerdict::from_bond_outcome(outcome),
    }
}

// ── Tests ────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan_context::{
        AuditMode, IntentAnchorBuilder, PlanContextBuilder, QualityFloor, ScopeDimension,
    };

    fn mk_anchor(caps: &[&str], v: u32, h: u32, dv: u32, dh: u32) -> PlanContext {
        let anchor = IntentAnchorBuilder::new()
            .anchor_id("a1")
            .plan_id("p1")
            .permits(caps.iter().copied())
            .signer_threshold(1)
            .signer_count(1)
            .build()
            .expect("anchor");
        let scope = ScopeDimension::new(v, h, dv, dh).expect("scope");
        let qf = QualityFloor::new(5_000).expect("qf");
        let mut b = PlanContextBuilder::new()
            .plan_id("p1")
            .intent_anchor(anchor)
            .scope_dimension(scope)
            .quality_floor(qf)
            .audit_mode(AuditMode::Standard)
            .created_at_epoch(1);
        // PlanContext::build requires a non-empty capability_ids subset.
        for c in caps {
            b = b.capability(*c);
        }
        b.build().expect("plan")
    }

    #[test]
    fn verdict_rank_strictly_increasing() {
        assert!(DriftVerdict::Clean.rank() < DriftVerdict::Warn.rank());
        assert!(DriftVerdict::Warn.rank() < DriftVerdict::Block.rank());
    }

    #[test]
    fn verdict_display_stable() {
        assert_eq!(format!("{}", DriftVerdict::Clean), "clean");
        assert_eq!(format!("{}", DriftVerdict::Warn), "warn");
        assert_eq!(format!("{}", DriftVerdict::Block), "block");
    }

    #[test]
    fn config_default_conservative() {
        let c = DriftConfig::default();
        assert_eq!(c.warn_threshold_bps, 500);
        assert_eq!(c.block_threshold_bps, 2_000);
        assert_eq!(c.capability_overflow_block_count, 1);
        assert!(c.validated().is_ok());
    }

    #[test]
    fn config_rejects_inverted_thresholds() {
        let c = DriftConfig {
            warn_threshold_bps: 2_000,
            block_threshold_bps: 500,
            capability_overflow_block_count: 1,
        };
        assert_eq!(c.validated().unwrap_err(), DriftError::ThresholdsInverted);
    }

    #[test]
    fn config_rejects_oversize_threshold() {
        let c = DriftConfig {
            warn_threshold_bps: 1,
            block_threshold_bps: 10_001,
            capability_overflow_block_count: 1,
        };
        assert_eq!(c.validated().unwrap_err(), DriftError::ThresholdOverflow);
    }

    #[test]
    fn realized_scope_rejects_bad_capability() {
        assert_eq!(
            RealizedScope::new(vec!["".into()], 0, 0).unwrap_err(),
            DriftError::BadCapability
        );
        assert_eq!(
            RealizedScope::new(vec!["has space".into()], 0, 0).unwrap_err(),
            DriftError::BadCapability
        );
        let too_long = "a".repeat(MAX_CAPABILITY_LEN + 1);
        assert_eq!(
            RealizedScope::new(vec![too_long], 0, 0).unwrap_err(),
            DriftError::BadCapability
        );
    }

    #[test]
    fn realized_scope_rejects_too_many_caps() {
        let caps: Vec<String> = (0..MAX_REALIZED_CAPABILITIES + 1)
            .map(|i| format!("cap.{i}"))
            .collect();
        assert_eq!(
            RealizedScope::new(caps, 0, 0).unwrap_err(),
            DriftError::TooManyCapabilities
        );
    }

    #[test]
    fn realized_scope_dedups_and_sorts() {
        let r = RealizedScope::new(
            vec!["b".into(), "a".into(), "a".into(), "c".into()],
            1,
            2,
        )
        .unwrap();
        assert_eq!(r.capabilities, vec!["a", "b", "c"]);
    }

    #[test]
    fn canonical_bytes_deterministic() {
        let r1 = RealizedScope::new(vec!["a".into(), "b".into()], 1, 2).unwrap();
        let r2 = RealizedScope::new(vec!["b".into(), "a".into()], 1, 2).unwrap();
        assert_eq!(r1.canonical_bytes(), r2.canonical_bytes());
    }

    #[test]
    fn digest_hex_is_32_bytes_hex() {
        let r = RealizedScope::new(vec!["a".into()], 0, 0).unwrap();
        let d = r.digest_hex();
        assert_eq!(d.len(), 64);
        assert!(d.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
    }

    #[test]
    fn clean_when_subset_within_envelope() {
        let anchor = mk_anchor(&["cap.a", "cap.b"], 10, 10, 5, 5);
        let realized = RealizedScope::new(vec!["cap.a".into()], 12, 13).unwrap();
        let rep = detect_drift(&anchor, &realized, DriftConfig::default());
        assert_eq!(rep.verdict, DriftVerdict::Clean);
        assert_eq!(rep.capability_overflow_count, 0);
        assert_eq!(rep.vertical_overflow, 0);
        assert_eq!(rep.horizontal_overflow, 0);
    }

    #[test]
    fn block_on_any_capability_outside_anchor() {
        let anchor = mk_anchor(&["cap.a"], 10, 10, 5, 5);
        let realized = RealizedScope::new(vec!["cap.a".into(), "cap.evil".into()], 10, 10).unwrap();
        let rep = detect_drift(&anchor, &realized, DriftConfig::default());
        assert_eq!(rep.verdict, DriftVerdict::Block);
        assert_eq!(rep.capability_overflow_count, 1);
    }

    #[test]
    fn vertical_overflow_bumps_drift() {
        let anchor = mk_anchor(&["cap.a"], 10, 10, 5, 5);
        // upper = (15, 15). vertical=16 overflows by 1.
        let realized = RealizedScope::new(vec!["cap.a".into()], 16, 10).unwrap();
        let rep = detect_drift(&anchor, &realized, DriftConfig::default());
        assert_eq!(rep.vertical_overflow, 1);
        assert_eq!(rep.horizontal_overflow, 0);
        // denom = 1 + 2 = 3. overflow=1. bps = 10000/3 = 3333. >= block 2000 → Block.
        assert_eq!(rep.verdict, DriftVerdict::Block);
    }

    #[test]
    fn horizontal_overflow_bumps_drift() {
        let anchor = mk_anchor(&["cap.a"], 10, 10, 5, 5);
        let realized = RealizedScope::new(vec!["cap.a".into()], 10, 16).unwrap();
        let rep = detect_drift(&anchor, &realized, DriftConfig::default());
        assert_eq!(rep.vertical_overflow, 0);
        assert_eq!(rep.horizontal_overflow, 1);
    }

    #[test]
    fn warn_mid_range_no_cap_overflow() {
        // Many realized caps, one axis overflow: denominator larger, drift smaller.
        let anchor = mk_anchor(
            &[
                "cap.a", "cap.b", "cap.c", "cap.d", "cap.e", "cap.f", "cap.g", "cap.h",
                "cap.i", "cap.j", "cap.k", "cap.l", "cap.m", "cap.n", "cap.o", "cap.p",
                "cap.q", "cap.r",
            ],
            10, 10, 5, 5,
        );
        let realized_caps: Vec<String> = (0..18)
            .map(|i| format!("cap.{}", (b'a' + i) as char))
            .collect();
        let realized = RealizedScope::new(realized_caps, 16, 10).unwrap();
        // denom = 18 + 2 = 20; cap overflow = 0 (all permitted); axis overflow = 1.
        // drift_bps = 1 * 10000 / 20 = 500. >= warn 500, < block 2000 → Warn.
        let rep = detect_drift(&anchor, &realized, DriftConfig::default());
        assert_eq!(rep.capability_overflow_count, 0);
        assert_eq!(rep.verdict, DriftVerdict::Warn);
    }

    #[test]
    fn drift_bps_saturates_at_10000() {
        let anchor = mk_anchor(&["cap.a"], 0, 0, 0, 0);
        // All axis overflow.
        let realized = RealizedScope::new(vec![], 1, 1).unwrap();
        let rep = detect_drift(&anchor, &realized, DriftConfig::default());
        // denom = 0 + 2 = 2, overflow = 2, bps = 10000. Block.
        assert_eq!(rep.drift_bps, 10_000);
        assert_eq!(rep.verdict, DriftVerdict::Block);
    }

    #[test]
    fn invalid_config_returns_block_report() {
        let anchor = mk_anchor(&["cap.a"], 10, 10, 5, 5);
        let realized = RealizedScope::new(vec!["cap.a".into()], 10, 10).unwrap();
        let bad = DriftConfig {
            warn_threshold_bps: 3_000,
            block_threshold_bps: 1_000,
            capability_overflow_block_count: 1,
        };
        let rep = detect_drift(&anchor, &realized, bad);
        assert_eq!(rep.verdict, DriftVerdict::Block);
        assert_eq!(rep.drift_bps, 10_000);
    }

    #[test]
    fn digests_present_and_deterministic() {
        let anchor = mk_anchor(&["cap.a"], 10, 10, 5, 5);
        let realized = RealizedScope::new(vec!["cap.a".into()], 10, 10).unwrap();
        let r1 = detect_drift(&anchor, &realized, DriftConfig::default());
        let r2 = detect_drift(&anchor, &realized, DriftConfig::default());
        assert_eq!(r1, r2);
        assert_eq!(r1.anchor_digest.len(), 64);
        assert_eq!(r1.realized_digest.len(), 64);
    }

    #[test]
    fn capability_overflow_block_count_tunable() {
        let anchor = mk_anchor(&["cap.a"], 10, 10, 5, 5);
        let realized = RealizedScope::new(vec!["cap.a".into(), "cap.x".into()], 10, 10).unwrap();
        // With tunable at 3 and only 1 overflow, bps alone drives the verdict.
        let cfg = DriftConfig {
            warn_threshold_bps: 500,
            block_threshold_bps: 2_000,
            capability_overflow_block_count: 3,
        };
        let rep = detect_drift(&anchor, &realized, cfg);
        // denom = 2 + 2 = 4. overflow = 1. bps = 2500. >= block 2000 → Block (via bps, not cap floor).
        assert_eq!(rep.verdict, DriftVerdict::Block);
        assert_eq!(rep.capability_overflow_count, 1);
    }

    #[test]
    fn serde_roundtrip_deny_unknown_fields() {
        let rep = DriftReport {
            anchor_digest: "a".repeat(64),
            realized_digest: "b".repeat(64),
            capability_overflow_count: 0,
            vertical_overflow: 0,
            horizontal_overflow: 0,
            drift_bps: 0,
            verdict: DriftVerdict::Clean,
        };
        let j = serde_json::to_string(&rep).unwrap();
        let back: DriftReport = serde_json::from_str(&j).unwrap();
        assert_eq!(rep, back);
        let bad = r#"{"anchor_digest":"a","realized_digest":"b","capability_overflow_count":0,
            "vertical_overflow":0,"horizontal_overflow":0,"drift_bps":0,"verdict":"Clean","extra":1}"#;
        assert!(serde_json::from_str::<DriftReport>(bad).is_err());
    }

    #[test]
    fn verdict_serializes_as_tag() {
        let s = serde_json::to_string(&DriftVerdict::Warn).unwrap();
        assert_eq!(s, "\"Warn\"");
    }

    // ── Bonded verdict (Drift #D) ──────────────────────────────────────────

    #[test]
    fn bonded_projection_admitted_is_clean() {
        let v = BondedDriftVerdict::from_bond_outcome(&DriftBondOutcome::Admitted);
        assert_eq!(v, BondedDriftVerdict::Clean);
        assert_eq!(v.rank(), 0);
    }

    #[test]
    fn bonded_projection_warn_only_is_warn_with_zero_premium() {
        let v = BondedDriftVerdict::from_bond_outcome(&DriftBondOutcome::WarnOnly {
            drift_bps: 750,
        });
        assert_eq!(
            v,
            BondedDriftVerdict::Warn {
                drift_bps: 750,
                premium_units: 0,
            }
        );
    }

    #[test]
    fn bonded_projection_bond_covered_carries_premium() {
        let v = BondedDriftVerdict::from_bond_outcome(&DriftBondOutcome::BondCovered {
            drift_bps: 1_500,
            premium_units: 42,
        });
        assert_eq!(
            v,
            BondedDriftVerdict::Warn {
                drift_bps: 1_500,
                premium_units: 42,
            }
        );
        assert_eq!(v.rank(), 1);
    }

    #[test]
    fn bonded_projection_shortfall_is_block() {
        let v = BondedDriftVerdict::from_bond_outcome(&DriftBondOutcome::Shortfall {
            drift_bps: 2_500,
            slash_units: 100,
        });
        assert_eq!(
            v,
            BondedDriftVerdict::Block {
                reason: BondedBlockReason::Shortfall {
                    drift_bps: 2_500,
                    slash_units: 100,
                }
            }
        );
        assert_eq!(v.rank(), 2);
    }

    #[test]
    fn bonded_projection_hard_ceiling_is_block() {
        let v = BondedDriftVerdict::from_bond_outcome(&DriftBondOutcome::HardCeilingDeny);
        assert_eq!(
            v,
            BondedDriftVerdict::Block {
                reason: BondedBlockReason::HardCeilingDeny
            }
        );
    }

    #[test]
    fn bonded_capability_overflow_overrides_bond_outcome() {
        // Anchor permits only cap.a, realized adds cap.x → scope-side Block with
        // cap_overflow=1. Even though the bond outcome is Admitted, the bonded
        // verdict is Block(CapabilityOverflow).
        let anchor = mk_anchor(&["cap.a"], 10, 10, 5, 5);
        let realized =
            RealizedScope::new(vec!["cap.a".into(), "cap.x".into()], 10, 10).unwrap();
        let rep = detect_drift_bonded(
            &anchor,
            &realized,
            &DriftBondOutcome::Admitted,
            DriftConfig::default(),
            None,
            None,
        );
        assert_eq!(
            rep.verdict,
            BondedDriftVerdict::Block {
                reason: BondedBlockReason::CapabilityOverflow { count: 1 }
            }
        );
    }

    #[test]
    fn bonded_clean_scope_plus_shortfall_is_block_shortfall() {
        let anchor = mk_anchor(&["cap.a"], 10, 10, 5, 5);
        let realized = RealizedScope::new(vec!["cap.a".into()], 10, 10).unwrap();
        let rep = detect_drift_bonded(
            &anchor,
            &realized,
            &DriftBondOutcome::Shortfall {
                drift_bps: 3_000,
                slash_units: 10,
            },
            DriftConfig::default(),
            None,
            None,
        );
        assert_eq!(
            rep.verdict,
            BondedDriftVerdict::Block {
                reason: BondedBlockReason::Shortfall {
                    drift_bps: 3_000,
                    slash_units: 10,
                }
            }
        );
    }

    #[test]
    fn bonded_digest_mismatch_blocks_fail_closed() {
        let anchor_digest: [u8; 32] = [7u8; 32];
        let live_digest: [u8; 32] = [8u8; 32];
        let anchor = IntentAnchorBuilder::new()
            .anchor_id("a1")
            .plan_id("p1")
            .permits(["cap.a"])
            .signer_threshold(1)
            .signer_count(1)
            .build()
            .unwrap();
        let scope = ScopeDimension::new(10, 10, 5, 5).unwrap();
        let qf = QualityFloor::new(5_000).unwrap();
        let anchor = PlanContextBuilder::new()
            .plan_id("p1")
            .intent_anchor(anchor)
            .scope_dimension(scope)
            .quality_floor(qf)
            .audit_mode(AuditMode::Standard)
            .capability("cap.a")
            .drift_guard_digest(anchor_digest)
            .created_at_epoch(1)
            .build()
            .unwrap();
        let realized = RealizedScope::new(vec!["cap.a".into()], 10, 10).unwrap();
        let rep = detect_drift_bonded(
            &anchor,
            &realized,
            &DriftBondOutcome::Admitted,
            DriftConfig::default(),
            Some(&live_digest),
            None,
        );
        assert_eq!(
            rep.verdict,
            BondedDriftVerdict::Block {
                reason: BondedBlockReason::GuardDigestMismatch
            }
        );
    }

    #[test]
    fn bonded_digest_match_passes_through_to_outcome() {
        let digest: [u8; 32] = [3u8; 32];
        let anchor = IntentAnchorBuilder::new()
            .anchor_id("a1")
            .plan_id("p1")
            .permits(["cap.a"])
            .signer_threshold(1)
            .signer_count(1)
            .build()
            .unwrap();
        let scope = ScopeDimension::new(10, 10, 5, 5).unwrap();
        let qf = QualityFloor::new(5_000).unwrap();
        let anchor = PlanContextBuilder::new()
            .plan_id("p1")
            .intent_anchor(anchor)
            .scope_dimension(scope)
            .quality_floor(qf)
            .audit_mode(AuditMode::Standard)
            .capability("cap.a")
            .drift_guard_digest(digest)
            .drift_market_digest(digest)
            .created_at_epoch(1)
            .build()
            .unwrap();
        let realized = RealizedScope::new(vec!["cap.a".into()], 10, 10).unwrap();
        let rep = detect_drift_bonded(
            &anchor,
            &realized,
            &DriftBondOutcome::WarnOnly { drift_bps: 400 },
            DriftConfig::default(),
            Some(&digest),
            Some(&digest),
        );
        assert_eq!(
            rep.verdict,
            BondedDriftVerdict::Warn {
                drift_bps: 400,
                premium_units: 0
            }
        );
    }

    #[test]
    fn bonded_report_serde_roundtrip() {
        let rep = BondedDriftReport {
            scope: DriftReport {
                anchor_digest: "a".repeat(64),
                realized_digest: "b".repeat(64),
                capability_overflow_count: 0,
                vertical_overflow: 0,
                horizontal_overflow: 0,
                drift_bps: 0,
                verdict: DriftVerdict::Clean,
            },
            verdict: BondedDriftVerdict::Clean,
        };
        let j = serde_json::to_string(&rep).unwrap();
        let back: BondedDriftReport = serde_json::from_str(&j).unwrap();
        assert_eq!(rep, back);
    }
}
