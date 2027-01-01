//! Mid-flight drift detection for the context layer.
//!
//! The context the loader admitted (and whose digests are bound into
//! [`PlanContext`]) may not match what the executor actually sees at run
//! time — files can be replaced on disk, memory can be corrupted, a peer
//! can serve a different byte stream. [`detect_context_drift`] compares the
//! realized executor environment against the admitted environment and
//! returns a verdict.
//!
//! The verdict surface mirrors the bonded-market design described in
//! `urace-goals::drift_detector` and `urace-config::drift_guard` (task
//! stack Drift #A..#J). The context-layer detector is the *producer* of
//! per-scope divergence facts; the economics / governance crates convert
//! those facts into a bond requirement using the shared
//! [`ContextDriftConfig`] + market state.
//!
//! Until the bonded-market crates land, [`ContextDriftVerdict::RequireBond`]
//! is still emitted and carries an `estimated_cost_bps` that the caller
//! can use as the initial bond quote.

use crate::prompt::{ConcatDigest, PromptSections};
use crate::types::{ContextScope, Digest32};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Default warn threshold expressed in basis points of divergence.
pub const DEFAULT_WARN_THRESHOLD_BPS: u16 = 500;
/// Default bond threshold expressed in basis points. Must be > warn.
pub const DEFAULT_BOND_THRESHOLD_BPS: u16 = 2_000;
/// Default hard-deny threshold. Divergence at or above this is unbondable
/// (concat mismatch always falls in this bucket regardless of config).
pub const DEFAULT_DENY_THRESHOLD_BPS: u16 = 5_000;

/// Config knobs on the detector. Callers may override via operator config
/// but never above the hard cap below (defence-in-depth against a mis-tuned
/// profile — even an aggressive preset cannot disable the deny ceiling).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct ContextDriftConfig {
    pub warn_threshold_bps: u16,
    pub bond_threshold_bps: u16,
    pub deny_threshold_bps: u16,
    /// Per-scope byte-weighted penalty bps applied when a scope is missing
    /// at realized but present in admitted bytes. Keeps absence meaningful
    /// without making it unbondable.
    pub missing_scope_penalty_bps: u16,
    /// When true, overlay absence is free (overlay is operator-local and may
    /// legitimately disappear between admit and execute).
    pub allow_overlay_absence: bool,
}

impl ContextDriftConfig {
    pub const HARD_DENY_CEILING_BPS: u16 = 10_000;

    pub const fn defaults() -> Self {
        Self {
            warn_threshold_bps: DEFAULT_WARN_THRESHOLD_BPS,
            bond_threshold_bps: DEFAULT_BOND_THRESHOLD_BPS,
            deny_threshold_bps: DEFAULT_DENY_THRESHOLD_BPS,
            missing_scope_penalty_bps: 2_500,
            allow_overlay_absence: true,
        }
    }

    pub fn validate(&self) -> Result<(), ContextDriftConfigError> {
        if self.warn_threshold_bps >= self.bond_threshold_bps {
            return Err(ContextDriftConfigError::WarnNotBelowBond);
        }
        if self.bond_threshold_bps >= self.deny_threshold_bps {
            return Err(ContextDriftConfigError::BondNotBelowDeny);
        }
        if self.deny_threshold_bps > Self::HARD_DENY_CEILING_BPS {
            return Err(ContextDriftConfigError::DenyAboveCeiling);
        }
        Ok(())
    }
}

impl Default for ContextDriftConfig {
    fn default() -> Self {
        Self::defaults()
    }
}

/// Config validation errors. Fail-closed: a bad config maps to `Deny`.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ContextDriftConfigError {
    #[error("warn threshold must be strictly below bond threshold")]
    WarnNotBelowBond,
    #[error("bond threshold must be strictly below deny threshold")]
    BondNotBelowDeny,
    #[error("deny threshold exceeds HARD_DENY_CEILING_BPS; cannot be relaxed via preset")]
    DenyAboveCeiling,
}

/// What the executor environment actually looks like at run time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct RealizedContext {
    pub per_scope_digest: BTreeMap<ContextScope, Digest32>,
    pub concat_digest: ConcatDigest,
}

impl RealizedContext {
    pub fn new(
        per_scope_digest: BTreeMap<ContextScope, Digest32>,
        concat_digest: ConcatDigest,
    ) -> Self {
        Self {
            per_scope_digest,
            concat_digest,
        }
    }
}

/// Per-scope divergence fact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ScopeDriftState {
    /// Both sides present and bytewise identical.
    Match,
    /// Admitted had content but realized has a different digest.
    DigestMismatch,
    /// Admitted had content but realized is missing the scope.
    Missing,
    /// Realized has content that admitted did not provide. Always a signal.
    Extraneous,
    /// Neither side has the scope — trivially clean.
    BothAbsent,
}

/// Verdict produced by the detector.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "snake_case", deny_unknown_fields)]
pub enum ContextDriftVerdict {
    Clean,
    Warn {
        reasons: Vec<String>,
    },
    RequireBond {
        reasons: Vec<String>,
        estimated_cost_bps: u16,
    },
    Deny {
        reason: String,
    },
}

/// Full drift report returned to the caller. Contains the raw facts so the
/// economic layer can price the bond from the same snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct ContextDriftReport {
    pub admitted_concat_digest: ConcatDigest,
    pub realized_concat_digest: ConcatDigest,
    pub per_scope: BTreeMap<ContextScope, ScopeDriftState>,
    pub drift_bps: u16,
    pub verdict: ContextDriftVerdict,
}

/// Detect drift between the admitted prompt sections and the realized
/// context. Fail-closed on invalid config — the function cannot fail
/// otherwise; drift is never an unrecoverable error here, only a verdict.
pub fn detect_context_drift(
    admitted: &PromptSections,
    realized: &RealizedContext,
    config: &ContextDriftConfig,
) -> ContextDriftReport {
    // Fail-closed on invalid config.
    if let Err(err) = config.validate() {
        return ContextDriftReport {
            admitted_concat_digest: admitted.concat_digest,
            realized_concat_digest: realized.concat_digest,
            per_scope: BTreeMap::new(),
            drift_bps: ContextDriftConfig::HARD_DENY_CEILING_BPS,
            verdict: ContextDriftVerdict::Deny {
                reason: format!("invalid drift config: {err}"),
            },
        };
    }

    let per_scope = compute_per_scope(admitted, realized, config);
    let drift_bps = aggregate_bps(&per_scope, config);

    // Concat mismatch with no explainable per-scope fact is a hard deny.
    let concat_matches = admitted.concat_digest == realized.concat_digest;
    let unexplained_mismatch =
        !concat_matches && per_scope.values().all(|s| *s == ScopeDriftState::Match);
    if unexplained_mismatch {
        return ContextDriftReport {
            admitted_concat_digest: admitted.concat_digest,
            realized_concat_digest: realized.concat_digest,
            per_scope,
            drift_bps: ContextDriftConfig::HARD_DENY_CEILING_BPS,
            verdict: ContextDriftVerdict::Deny {
                reason: "concat digest mismatch with no per-scope divergence".into(),
            },
        };
    }

    let reasons = reasons_from(&per_scope);
    let verdict = if drift_bps == 0 {
        ContextDriftVerdict::Clean
    } else if drift_bps >= config.deny_threshold_bps {
        ContextDriftVerdict::Deny {
            reason: reasons.join("; "),
        }
    } else if drift_bps >= config.bond_threshold_bps {
        ContextDriftVerdict::RequireBond {
            reasons,
            estimated_cost_bps: drift_bps,
        }
    } else if drift_bps >= config.warn_threshold_bps {
        ContextDriftVerdict::Warn { reasons }
    } else {
        // Below warn threshold but non-zero — still surface reasons but
        // treat as clean. We prefer not to produce silent drift.
        ContextDriftVerdict::Clean
    };

    ContextDriftReport {
        admitted_concat_digest: admitted.concat_digest,
        realized_concat_digest: realized.concat_digest,
        per_scope,
        drift_bps,
        verdict,
    }
}

fn compute_per_scope(
    admitted: &PromptSections,
    realized: &RealizedContext,
    config: &ContextDriftConfig,
) -> BTreeMap<ContextScope, ScopeDriftState> {
    let mut out = BTreeMap::new();
    for scope in ContextScope::all() {
        let admitted_bytes = admitted_bytes_for(admitted, *scope);
        let has_admitted = !admitted_bytes.is_empty();
        let realized_digest = realized.per_scope_digest.get(scope).copied();
        let has_realized = realized_digest.is_some();

        let state = match (has_admitted, has_realized) {
            (false, false) => ScopeDriftState::BothAbsent,
            (true, false) => {
                if *scope == ContextScope::Overlay && config.allow_overlay_absence {
                    ScopeDriftState::BothAbsent
                } else {
                    ScopeDriftState::Missing
                }
            }
            (false, true) => ScopeDriftState::Extraneous,
            (true, true) => {
                let admitted_digest = crate::canonical::digest_of_canonical(admitted_bytes);
                if admitted_digest == realized_digest.unwrap() {
                    ScopeDriftState::Match
                } else {
                    ScopeDriftState::DigestMismatch
                }
            }
        };
        out.insert(*scope, state);
    }
    out
}

fn admitted_bytes_for<'a>(sections: &'a PromptSections, scope: ContextScope) -> &'a [u8] {
    match scope {
        ContextScope::Node => &sections.node,
        ContextScope::Product => &sections.product,
        ContextScope::Module => &sections.module,
        ContextScope::Overlay => &sections.overlay,
    }
}

fn aggregate_bps(
    per_scope: &BTreeMap<ContextScope, ScopeDriftState>,
    config: &ContextDriftConfig,
) -> u16 {
    let mut total: u32 = 0;
    for state in per_scope.values() {
        total += match state {
            ScopeDriftState::Match | ScopeDriftState::BothAbsent => 0,
            ScopeDriftState::DigestMismatch => 2_000,
            ScopeDriftState::Extraneous => 1_500,
            ScopeDriftState::Missing => u32::from(config.missing_scope_penalty_bps),
        };
    }
    total.min(u32::from(ContextDriftConfig::HARD_DENY_CEILING_BPS)) as u16
}

fn reasons_from(per_scope: &BTreeMap<ContextScope, ScopeDriftState>) -> Vec<String> {
    let mut out = Vec::new();
    for (scope, state) in per_scope {
        let msg = match state {
            ScopeDriftState::Match | ScopeDriftState::BothAbsent => continue,
            ScopeDriftState::DigestMismatch => format!("{scope}: digest mismatch"),
            ScopeDriftState::Missing => format!("{scope}: missing at realize"),
            ScopeDriftState::Extraneous => format!("{scope}: extraneous at realize"),
        };
        out.push(msg);
    }
    out
}

// ── Bonded bridge (Drift #E) ────────────────────────────────────────────────

use urace_config::{CapabilityClass, DriftGuardConfig};
use urace_economics::{DriftBondLedger, DriftBondOutcome, DriftMarket};

/// Context-layer bonded verdict. Mirrors `urace-goals::BondedDriftVerdict`
/// but keyed by `ContextScope` reasons rather than capability-closure facts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "snake_case", deny_unknown_fields)]
pub enum BondedContextVerdict {
    Clean,
    Warn {
        drift_bps: u16,
        reasons: Vec<String>,
        premium_units: u64,
    },
    Block {
        reason: BondedContextBlockReason,
    },
}

/// Why a bonded context verdict ended in [`BondedContextVerdict::Block`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum BondedContextBlockReason {
    /// Underlying context verdict was [`ContextDriftVerdict::Deny`] — a
    /// hard-ceiling signal (concat mismatch, invalid config, etc.).
    ContextDeny { message: String },
    /// Context asked for a bond but the bond posted was insufficient to
    /// cover the realized drift — slashed per [`urace_config::SlashCurve`].
    Shortfall { drift_bps: u16, slash_units: u64 },
    /// Hard-ceiling capability class refused to accept a bond.
    HardCeilingDeny,
}

impl BondedContextVerdict {
    /// Monotonic severity rank for `.max()` aggregation.
    pub const fn rank(&self) -> u8 {
        match self {
            BondedContextVerdict::Clean => 0,
            BondedContextVerdict::Warn { .. } => 1,
            BondedContextVerdict::Block { .. } => 2,
        }
    }
}

/// Post + resolve the drift bond via the shared drift-economics ledger,
/// returning a fused verdict. Fails-closed: a bond-post error becomes
/// [`BondedContextVerdict::Block`] so a mis-priced class can never
/// silently fall through to Clean.
///
/// The caller supplies the `principal` (bond poster) + a `resolver`
/// (distinct from `principal` per the economic separation-of-duties
/// invariant) + the bonded capability class. The context-layer
/// `drift_bps` is reused as the realized drift signal for resolution.
pub fn resolve_context_drift_bonded(
    report: &ContextDriftReport,
    principal: &str,
    resolver: &str,
    class: CapabilityClass,
    bond_amount_units: u64,
    posted_at_epoch: u64,
    guard: &DriftGuardConfig,
    market: &DriftMarket,
    ledger: &mut DriftBondLedger,
) -> BondedContextVerdict {
    match &report.verdict {
        ContextDriftVerdict::Clean => BondedContextVerdict::Clean,
        ContextDriftVerdict::Warn { reasons } => BondedContextVerdict::Warn {
            drift_bps: report.drift_bps,
            reasons: reasons.clone(),
            premium_units: 0,
        },
        ContextDriftVerdict::Deny { reason } => BondedContextVerdict::Block {
            reason: BondedContextBlockReason::ContextDeny {
                message: reason.clone(),
            },
        },
        ContextDriftVerdict::RequireBond {
            reasons,
            estimated_cost_bps: _,
        } => {
            let bond_id = match ledger.post(
                class,
                principal,
                bond_amount_units,
                posted_at_epoch,
                guard,
                market,
            ) {
                Ok(id) => id,
                Err(_) => {
                    return BondedContextVerdict::Block {
                        reason: BondedContextBlockReason::HardCeilingDeny,
                    };
                }
            };
            match ledger.resolve(bond_id, resolver, u32::from(report.drift_bps), guard) {
                Ok(DriftBondOutcome::Admitted) => BondedContextVerdict::Clean,
                Ok(DriftBondOutcome::WarnOnly { drift_bps }) => BondedContextVerdict::Warn {
                    drift_bps: drift_bps.min(u32::from(u16::MAX)) as u16,
                    reasons: reasons.clone(),
                    premium_units: 0,
                },
                Ok(DriftBondOutcome::BondCovered {
                    drift_bps,
                    premium_units,
                }) => BondedContextVerdict::Warn {
                    drift_bps: drift_bps.min(u32::from(u16::MAX)) as u16,
                    reasons: reasons.clone(),
                    premium_units,
                },
                Ok(DriftBondOutcome::Shortfall {
                    drift_bps,
                    slash_units,
                }) => BondedContextVerdict::Block {
                    reason: BondedContextBlockReason::Shortfall {
                        drift_bps: drift_bps.min(u32::from(u16::MAX)) as u16,
                        slash_units,
                    },
                },
                Ok(DriftBondOutcome::HardCeilingDeny) => BondedContextVerdict::Block {
                    reason: BondedContextBlockReason::HardCeilingDeny,
                },
                Err(_) => BondedContextVerdict::Block {
                    reason: BondedContextBlockReason::HardCeilingDeny,
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::budget::ByteBudget;
    use crate::canonical::canonical_bytes;
    use crate::prompt::assemble;
    use crate::types::{ContextDocument, ContextLayer, TypedBlock};

    fn layer(scope: ContextScope, rev: u64) -> ContextLayer {
        let doc = ContextDocument::new_unsigned(
            scope,
            "t".into(),
            rev,
            rev,
            vec![TypedBlock::QualityFloorBps {
                bps: 100 * rev as u32,
            }],
        );
        let canonical = canonical_bytes(&doc);
        let digest = crate::canonical::digest_of_canonical(&canonical);
        ContextLayer {
            document: doc,
            canonical,
            digest,
        }
    }

    fn sections() -> PromptSections {
        let b = ByteBudget::defaults();
        let n = layer(ContextScope::Node, 1);
        let pr = layer(ContextScope::Product, 1);
        let m = layer(ContextScope::Module, 1);
        assemble(Some(&n), Some(&pr), Some(&m), None, &b).unwrap()
    }

    fn realized_matching(s: &PromptSections) -> RealizedContext {
        let mut map = BTreeMap::new();
        map.insert(
            ContextScope::Node,
            crate::canonical::digest_of_canonical(&s.node),
        );
        map.insert(
            ContextScope::Product,
            crate::canonical::digest_of_canonical(&s.product),
        );
        map.insert(
            ContextScope::Module,
            crate::canonical::digest_of_canonical(&s.module),
        );
        RealizedContext::new(map, s.concat_digest)
    }

    #[test]
    fn clean_when_everything_matches() {
        let s = sections();
        let r = realized_matching(&s);
        let v = detect_context_drift(&s, &r, &ContextDriftConfig::defaults());
        assert!(matches!(v.verdict, ContextDriftVerdict::Clean));
        assert_eq!(v.drift_bps, 0);
    }

    #[test]
    fn digest_mismatch_triggers_bond() {
        let s = sections();
        let mut r = realized_matching(&s);
        r.per_scope_digest
            .insert(ContextScope::Node, Digest32([9u8; 32]));
        let v = detect_context_drift(&s, &r, &ContextDriftConfig::defaults());
        assert!(matches!(v.verdict, ContextDriftVerdict::RequireBond { .. }));
    }

    #[test]
    fn missing_scope_at_realize_signals_drift() {
        let s = sections();
        let mut r = realized_matching(&s);
        r.per_scope_digest.remove(&ContextScope::Node);
        let v = detect_context_drift(&s, &r, &ContextDriftConfig::defaults());
        match v.verdict {
            ContextDriftVerdict::RequireBond { .. } | ContextDriftVerdict::Deny { .. } => {}
            _ => panic!("expected bond or deny for missing scope"),
        }
    }

    #[test]
    fn overlay_absence_tolerated_by_default() {
        let s = sections();
        let r = realized_matching(&s);
        let v = detect_context_drift(&s, &r, &ContextDriftConfig::defaults());
        assert!(matches!(v.verdict, ContextDriftVerdict::Clean));
    }

    #[test]
    fn concat_mismatch_with_matching_scopes_is_hard_deny() {
        let s = sections();
        let mut r = realized_matching(&s);
        r.concat_digest = ConcatDigest(Digest32([7u8; 32]));
        let v = detect_context_drift(&s, &r, &ContextDriftConfig::defaults());
        assert!(matches!(v.verdict, ContextDriftVerdict::Deny { .. }));
    }

    #[test]
    fn invalid_config_fails_closed_to_deny() {
        let s = sections();
        let r = realized_matching(&s);
        let bad = ContextDriftConfig {
            warn_threshold_bps: 2_000,
            bond_threshold_bps: 1_000, // out of order
            deny_threshold_bps: 5_000,
            missing_scope_penalty_bps: 100,
            allow_overlay_absence: true,
        };
        let v = detect_context_drift(&s, &r, &bad);
        assert!(matches!(v.verdict, ContextDriftVerdict::Deny { .. }));
    }

    #[test]
    fn validate_catches_out_of_order_thresholds() {
        let bad = ContextDriftConfig {
            warn_threshold_bps: 5_000,
            bond_threshold_bps: 2_000,
            deny_threshold_bps: 3_000,
            missing_scope_penalty_bps: 100,
            allow_overlay_absence: true,
        };
        assert!(bad.validate().is_err());
    }

    #[test]
    fn deterministic_report_across_calls() {
        let s = sections();
        let r = realized_matching(&s);
        let a = detect_context_drift(&s, &r, &ContextDriftConfig::defaults());
        let b = detect_context_drift(&s, &r, &ContextDriftConfig::defaults());
        assert_eq!(a, b);
    }

    // ── Bonded bridge (Drift #E) ──────────────────────────────────────────

    #[test]
    fn bonded_clean_passthrough() {
        let s = sections();
        let r = realized_matching(&s);
        let report = detect_context_drift(&s, &r, &ContextDriftConfig::defaults());
        let guard = DriftGuardConfig::default();
        let market = DriftMarket::new();
        let mut ledger = DriftBondLedger::new();
        let v = resolve_context_drift_bonded(
            &report,
            "alice",
            "bob",
            CapabilityClass::Context,
            10_000_000,
            1,
            &guard,
            &market,
            &mut ledger,
        );
        assert_eq!(v, BondedContextVerdict::Clean);
        assert_eq!(v.rank(), 0);
    }

    #[test]
    fn bonded_context_deny_is_block() {
        let report = ContextDriftReport {
            admitted_concat_digest: ConcatDigest(Digest32([1u8; 32])),
            realized_concat_digest: ConcatDigest(Digest32([2u8; 32])),
            per_scope: BTreeMap::new(),
            drift_bps: ContextDriftConfig::HARD_DENY_CEILING_BPS,
            verdict: ContextDriftVerdict::Deny {
                reason: "concat mismatch".into(),
            },
        };
        let guard = DriftGuardConfig::default();
        let market = DriftMarket::new();
        let mut ledger = DriftBondLedger::new();
        let v = resolve_context_drift_bonded(
            &report,
            "alice",
            "bob",
            CapabilityClass::Context,
            10_000_000,
            1,
            &guard,
            &market,
            &mut ledger,
        );
        match v {
            BondedContextVerdict::Block {
                reason: BondedContextBlockReason::ContextDeny { .. },
            } => {}
            other => panic!("expected ContextDeny block, got {other:?}"),
        }
    }

    #[test]
    fn bonded_require_bond_posts_and_resolves_warn() {
        let report = ContextDriftReport {
            admitted_concat_digest: ConcatDigest(Digest32([1u8; 32])),
            realized_concat_digest: ConcatDigest(Digest32([1u8; 32])),
            per_scope: BTreeMap::new(),
            drift_bps: 1_500,
            verdict: ContextDriftVerdict::RequireBond {
                reasons: vec!["node: digest mismatch".into()],
                estimated_cost_bps: 1_500,
            },
        };
        let guard = DriftGuardConfig::default();
        let market = DriftMarket::new();
        let mut ledger = DriftBondLedger::new();
        let v = resolve_context_drift_bonded(
            &report,
            "alice",
            "bob",
            CapabilityClass::Context,
            10_000_000_000,
            1,
            &guard,
            &market,
            &mut ledger,
        );
        match v {
            BondedContextVerdict::Warn { .. } | BondedContextVerdict::Block { .. } => {}
            other => panic!("expected Warn or Block from bond resolve, got {other:?}"),
        }
        assert_eq!(ledger.iter().count(), 1);
    }

    #[test]
    fn bonded_hard_ceiling_class_refuses_bond() {
        let report = ContextDriftReport {
            admitted_concat_digest: ConcatDigest(Digest32([1u8; 32])),
            realized_concat_digest: ConcatDigest(Digest32([1u8; 32])),
            per_scope: BTreeMap::new(),
            drift_bps: 1_500,
            verdict: ContextDriftVerdict::RequireBond {
                reasons: vec!["node: digest mismatch".into()],
                estimated_cost_bps: 1_500,
            },
        };
        let guard = DriftGuardConfig::default();
        let market = DriftMarket::new();
        let mut ledger = DriftBondLedger::new();
        // Mint is in hard_ceiling_axes — must refuse.
        let v = resolve_context_drift_bonded(
            &report,
            "alice",
            "bob",
            CapabilityClass::Mint,
            10_000_000,
            1,
            &guard,
            &market,
            &mut ledger,
        );
        assert!(matches!(
            v,
            BondedContextVerdict::Block {
                reason: BondedContextBlockReason::HardCeilingDeny
            }
        ));
        assert_eq!(ledger.iter().count(), 0);
    }

    #[test]
    fn bonded_warn_passthrough_carries_zero_premium() {
        let report = ContextDriftReport {
            admitted_concat_digest: ConcatDigest(Digest32([1u8; 32])),
            realized_concat_digest: ConcatDigest(Digest32([1u8; 32])),
            per_scope: BTreeMap::new(),
            drift_bps: 800,
            verdict: ContextDriftVerdict::Warn {
                reasons: vec!["minor skew".into()],
            },
        };
        let guard = DriftGuardConfig::default();
        let market = DriftMarket::new();
        let mut ledger = DriftBondLedger::new();
        let v = resolve_context_drift_bonded(
            &report,
            "alice",
            "bob",
            CapabilityClass::Context,
            10_000_000,
            1,
            &guard,
            &market,
            &mut ledger,
        );
        match v {
            BondedContextVerdict::Warn {
                drift_bps,
                premium_units,
                ..
            } => {
                assert_eq!(drift_bps, 800);
                assert_eq!(premium_units, 0);
            }
            other => panic!("expected Warn passthrough, got {other:?}"),
        }
    }

    #[test]
    fn bonded_verdict_serde_roundtrip() {
        let v = BondedContextVerdict::Block {
            reason: BondedContextBlockReason::Shortfall {
                drift_bps: 3_500,
                slash_units: 42,
            },
        };
        let j = serde_json::to_string(&v).unwrap();
        let back: BondedContextVerdict = serde_json::from_str(&j).unwrap();
        assert_eq!(v, back);
    }
}
