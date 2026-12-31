//! Phase 0d.5 — QualityScorer bind + dry-run precondition.
//!
//! Before an admitted [`GoalSpec`] is dispatched to the executor, two
//! preconditions must hold:
//!
//! 1. **Quality floor** — a scorer emits a composite score (basis points,
//!    0..10_000) that must meet or exceed the configured floor. Scores are
//!    deterministic and integer-only — the canonical path never sees a
//!    `f32`.
//! 2. **Dry-run** — a `DryRunGate` simulates the operation without side
//!    effects. Any error aborts; a successful dry-run returns a predicted-
//!    side-effects summary so the caller can display or audit it.
//!
//! Fail-closed: `check_preconditions` returns a typed [`PreconditionError`]
//! on any negative branch. Score zero is always < floor > 0.

use crate::goal_spec::GoalSpec;
use crate::verb_catalog::{spec as v1_spec, VerbClass, VerbId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Quality score in basis points (0..=10_000). 10_000 = perfect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct QualityScore {
    pub score_bp: u32,
}

impl QualityScore {
    pub const MAX: u32 = 10_000;

    pub fn new(bp: u32) -> Self {
        Self {
            score_bp: bp.min(Self::MAX),
        }
    }
}

/// Per-dimension breakdown — useful for audit and disambiguation UX.
#[derive(Debug, Clone, Default)]
pub struct QualityBreakdown {
    pub composite: QualityScore,
    pub dimensions: BTreeMap<&'static str, u32>,
}

/// Deterministic scorer. Implementations must be referentially transparent —
/// identical inputs produce identical scores.
pub trait QualityScorer: Send + Sync {
    fn score(&self, goal: &GoalSpec) -> QualityBreakdown;
}

/// Reference scorer that emits a composite out of structural signals in the
/// spec itself. Suitable as a baseline and for conformance tests.
#[derive(Debug, Default, Clone)]
pub struct HeuristicQualityScorer;

impl QualityScorer for HeuristicQualityScorer {
    fn score(&self, goal: &GoalSpec) -> QualityBreakdown {
        let mut dims: BTreeMap<&'static str, u32> = BTreeMap::new();

        // Verb recognised in v1 catalog → 10_000, extension → 7_000, else 0.
        let verb_known = match goal.verb {
            VerbId::Extension(_) => 7_000,
            id if v1_spec(id).is_some() => 10_000,
            _ => 0,
        };
        dims.insert("verb_known", verb_known);

        // Title length sweet spot 8..=160 chars → 10_000, otherwise taper.
        let t = goal.title.chars().count() as u32;
        let title_score = if (8..=160).contains(&t) {
            10_000
        } else if t < 8 {
            (t * 1_000).min(8_000)
        } else {
            // Over long — subtract 100bp per char over 160, floor 1000bp.
            10_000u32
                .saturating_sub((t.saturating_sub(160)).saturating_mul(100))
                .max(1_000)
        };
        dims.insert("title_shape", title_score);

        // Reason presence: 2_000 for empty, 10_000 for 16..=800 chars, taper.
        let reason_score = match &goal.reason {
            None => 2_000,
            Some(r) => {
                let len = r.chars().count() as u32;
                if (16..=800).contains(&len) {
                    10_000
                } else if len < 16 {
                    2_000 + len * 500
                } else {
                    10_000u32
                        .saturating_sub((len.saturating_sub(800)).saturating_mul(10))
                        .max(3_000)
                }
            }
        };
        dims.insert("reason_shape", reason_score);

        // Write verbs with confirm token → 10_000; writes without → 0;
        // reads w/o token → 10_000.
        let confirm_score = match v1_spec(goal.verb).map(|s| s.class) {
            Some(VerbClass::WriteIrreversible) | Some(VerbClass::WriteReversible) => {
                if goal
                    .confirm_token
                    .as_deref()
                    .map(|t| !t.trim().is_empty())
                    .unwrap_or(false)
                {
                    10_000
                } else {
                    0
                }
            }
            _ => 10_000,
        };
        dims.insert("confirm_present", confirm_score);

        // Args saturation — up to 16 keys contributes positively; beyond, flat.
        let arg_score = (goal.args.len().min(16) as u32) * 625 + 1_000;
        dims.insert("args_bulk", arg_score);

        // Composite is mean of dimensions, truncated.
        let sum: u64 = dims.values().map(|v| *v as u64).sum();
        let n = dims.len() as u64;
        let composite = (sum / n.max(1)) as u32;

        QualityBreakdown {
            composite: QualityScore::new(composite),
            dimensions: dims,
        }
    }
}

/// Dry-run report: side-effect predictions without actually mutating state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DryRunReport {
    pub would_succeed: bool,
    pub predicted_side_effects: Vec<String>,
    pub estimated_cost_micro_ucr: u64,
}

#[derive(Debug, thiserror::Error, PartialEq, Clone)]
pub enum DryRunError {
    #[error("dry-run returned would_succeed=false for verb {0:?}: {1}")]
    WouldFail(VerbId, String),
    #[error("dry-run backend unavailable: {0}")]
    BackendUnavailable(String),
}

/// Dry-run gate implementation. Backends simulate the verb and return a
/// report; errors are fatal.
pub trait DryRunGate: Send + Sync {
    fn dry_run(&self, goal: &GoalSpec) -> Result<DryRunReport, DryRunError>;
}

/// Reference dry-run gate suitable for unit + conformance tests. For `Read`
/// verbs it always succeeds with zero cost. For write verbs it fabricates a
/// synthetic side-effect prediction and 1_µUSDC cost per arg.
#[derive(Debug, Default, Clone)]
pub struct DeterministicDryRunGate;

impl DryRunGate for DeterministicDryRunGate {
    fn dry_run(&self, goal: &GoalSpec) -> Result<DryRunReport, DryRunError> {
        let class = v1_spec(goal.verb).map(|s| s.class);
        let (effects, cost) = match class {
            Some(VerbClass::Read) | None => (vec![], 0u64),
            Some(VerbClass::WriteReversible) => (
                vec![format!("would-write-reversible: {:?}", goal.verb)],
                goal.args.len() as u64,
            ),
            Some(VerbClass::WriteIrreversible) => (
                vec![format!("would-write-irreversible: {:?}", goal.verb)],
                (goal.args.len() as u64).saturating_mul(10),
            ),
        };
        Ok(DryRunReport {
            would_succeed: true,
            predicted_side_effects: effects,
            estimated_cost_micro_ucr: cost,
        })
    }
}

/// Precondition config: floor + whether a dry-run is mandatory per class.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreconditionConfig {
    pub quality_floor_bp: u32,
    pub dry_run_required_for_writes: bool,
    pub dry_run_required_for_reads: bool,
}

impl Default for PreconditionConfig {
    fn default() -> Self {
        Self {
            quality_floor_bp: 6_000,
            dry_run_required_for_writes: true,
            dry_run_required_for_reads: false,
        }
    }
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum PreconditionError {
    #[error("quality score {score}bp below floor {floor}bp")]
    QualityFloorBreached { score: u32, floor: u32 },
    #[error("dry-run gate error: {0}")]
    DryRun(#[from] DryRunError),
}

/// Combined precondition check: scorer + dry-run. Fail-closed.
pub fn check_preconditions(
    goal: &GoalSpec,
    scorer: &dyn QualityScorer,
    dry_run: &dyn DryRunGate,
    cfg: &PreconditionConfig,
) -> Result<(QualityBreakdown, DryRunReport), PreconditionError> {
    let breakdown = scorer.score(goal);
    if breakdown.composite.score_bp < cfg.quality_floor_bp {
        return Err(PreconditionError::QualityFloorBreached {
            score: breakdown.composite.score_bp,
            floor: cfg.quality_floor_bp,
        });
    }

    let class = v1_spec(goal.verb).map(|s| s.class);
    let is_write = matches!(
        class,
        Some(VerbClass::WriteReversible) | Some(VerbClass::WriteIrreversible)
    );
    let run_dry_run =
        (is_write && cfg.dry_run_required_for_writes) || cfg.dry_run_required_for_reads;

    let report = if run_dry_run {
        let r = dry_run.dry_run(goal)?;
        if !r.would_succeed {
            return Err(PreconditionError::DryRun(DryRunError::WouldFail(
                goal.verb,
                "would_succeed=false".into(),
            )));
        }
        r
    } else {
        DryRunReport {
            would_succeed: true,
            predicted_side_effects: vec![],
            estimated_cost_micro_ucr: 0,
        }
    };

    Ok((breakdown, report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goal_spec::GOAL_SPEC_VERSION;
    use crate::verb_catalog::catalog_v1_hash;

    fn spec(verb: VerbId) -> GoalSpec {
        GoalSpec {
            goal_spec_version: GOAL_SPEC_VERSION,
            catalog_hash: hex::encode(catalog_v1_hash()),
            verb,
            scope: "implementation".into(),
            title: "do the right thing carefully".into(),
            reason: Some("because the user asked for exactly this operation".into()),
            args: BTreeMap::new(),
            confirm_token: Some("tok-ok".into()),
            nonce: hex::encode([1u8; 16]),
            epoch: 1,
        }
    }

    #[test]
    fn heuristic_scores_known_verb_high() {
        let s = spec(VerbId::AuthorityResolve);
        let out = HeuristicQualityScorer.score(&s);
        assert!(out.composite.score_bp >= 6_000);
        assert_eq!(*out.dimensions.get("verb_known").unwrap(), 10_000);
    }

    #[test]
    fn heuristic_scores_write_without_confirm_low() {
        let mut s = spec(VerbId::LedgerTokenMint);
        s.confirm_token = None;
        let out = HeuristicQualityScorer.score(&s);
        assert_eq!(*out.dimensions.get("confirm_present").unwrap(), 0);
    }

    #[test]
    fn heuristic_is_deterministic() {
        let s = spec(VerbId::AuthorityResolve);
        let a = HeuristicQualityScorer.score(&s);
        let b = HeuristicQualityScorer.score(&s);
        assert_eq!(a.composite, b.composite);
        assert_eq!(a.dimensions, b.dimensions);
    }

    #[test]
    fn deterministic_dry_run_for_read_zero_cost() {
        let s = spec(VerbId::AuthorityResolve);
        let r = DeterministicDryRunGate.dry_run(&s).unwrap();
        assert!(r.would_succeed);
        assert_eq!(r.estimated_cost_micro_ucr, 0);
        assert!(r.predicted_side_effects.is_empty());
    }

    #[test]
    fn deterministic_dry_run_for_write_predicts_effect() {
        let mut s = spec(VerbId::LedgerTokenMint);
        s.args.insert("amount".into(), serde_json::json!(100));
        let r = DeterministicDryRunGate.dry_run(&s).unwrap();
        assert!(r.would_succeed);
        assert_eq!(r.predicted_side_effects.len(), 1);
        assert!(r.estimated_cost_micro_ucr > 0);
    }

    #[test]
    fn preconditions_gate_passes_for_high_quality_read() {
        let s = spec(VerbId::AuthorityResolve);
        let cfg = PreconditionConfig::default();
        let (brk, rpt) = check_preconditions(
            &s,
            &HeuristicQualityScorer,
            &DeterministicDryRunGate,
            &cfg,
        )
        .expect("admits");
        assert!(brk.composite.score_bp >= cfg.quality_floor_bp);
        assert!(rpt.would_succeed);
    }

    #[test]
    fn preconditions_gate_rejects_below_floor() {
        let mut s = spec(VerbId::AuthorityResolve);
        s.title = "x".into(); // very short → title_shape=1000
        s.reason = None;
        let cfg = PreconditionConfig {
            quality_floor_bp: 9_500,
            ..PreconditionConfig::default()
        };
        let err = check_preconditions(
            &s,
            &HeuristicQualityScorer,
            &DeterministicDryRunGate,
            &cfg,
        )
        .unwrap_err();
        assert!(matches!(err, PreconditionError::QualityFloorBreached { .. }));
    }

    #[test]
    fn preconditions_gate_runs_dry_run_for_writes() {
        let s = spec(VerbId::LedgerTokenMint);
        let cfg = PreconditionConfig::default();
        let (_, rpt) = check_preconditions(
            &s,
            &HeuristicQualityScorer,
            &DeterministicDryRunGate,
            &cfg,
        )
        .expect("admits");
        assert!(!rpt.predicted_side_effects.is_empty());
    }

    #[test]
    fn preconditions_gate_propagates_dry_run_error() {
        struct AlwaysFail;
        impl DryRunGate for AlwaysFail {
            fn dry_run(&self, _: &GoalSpec) -> Result<DryRunReport, DryRunError> {
                Err(DryRunError::BackendUnavailable("down".into()))
            }
        }
        let s = spec(VerbId::LedgerTokenMint);
        let err = check_preconditions(
            &s,
            &HeuristicQualityScorer,
            &AlwaysFail,
            &PreconditionConfig::default(),
        )
        .unwrap_err();
        assert!(matches!(err, PreconditionError::DryRun(_)));
    }

    #[test]
    fn preconditions_gate_dry_run_would_fail_rejected() {
        struct WontDoIt;
        impl DryRunGate for WontDoIt {
            fn dry_run(&self, _: &GoalSpec) -> Result<DryRunReport, DryRunError> {
                Ok(DryRunReport {
                    would_succeed: false,
                    predicted_side_effects: vec![],
                    estimated_cost_micro_ucr: 0,
                })
            }
        }
        let s = spec(VerbId::LedgerTokenMint);
        let err = check_preconditions(
            &s,
            &HeuristicQualityScorer,
            &WontDoIt,
            &PreconditionConfig::default(),
        )
        .unwrap_err();
        assert!(matches!(
            err,
            PreconditionError::DryRun(DryRunError::WouldFail(_, _))
        ));
    }
}
