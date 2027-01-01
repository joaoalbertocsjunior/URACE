//! H8 — Executor attribution + cheapest-proven-price selector.
//!
//! On every mint, URACE records *who* produced the feature (`executor_id`
//! of the AI/API/system/aggregator that built it) and *what* they
//! declared the price should be. Multiple executors may declare for the
//! same `feature_hash` (e.g. in a bake-off). The ledger retains every
//! declaration and the mint-price selector picks:
//!
//!     min(declared_price_units) over { d : d.evidence_grade ≥ threshold }
//!
//! — the cheapest declaration that is actually *proven* at the required
//! grade. Below-threshold declarations are ignored (laundering guard —
//! an unverified E0 claim cannot be the cheapest; it is not evidence).
//!
//! Pure-policy: no side effects. Caller owns the mint ledger; this
//! module only answers "which attribution and what price?".
//!
//! Scope: applies to both rails for attribution. On MetaOnly the
//! selector still runs for routing/consensus purposes but no UCR mint
//! follows; on Required the winning price becomes the mint price.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urace_types::EconomyScope;

use crate::mutation_gate::EvidenceGrade;

/// Numeric rank for comparison: `E0=0 < E1 < E2 < E3`.
pub fn grade_rank(g: &EvidenceGrade) -> u8 {
    match g {
        EvidenceGrade::E0 => 0,
        EvidenceGrade::E1 => 1,
        EvidenceGrade::E2 => 2,
        EvidenceGrade::E3 => 3,
    }
}

/// Serializable copy of `EvidenceGrade` (the upstream type lacks serde
/// derives). Kept in-crate to avoid editing `mutation_gate.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EvidenceGradeTag {
    E0,
    E1,
    E2,
    E3,
}

impl EvidenceGradeTag {
    pub fn from_grade(g: &EvidenceGrade) -> EvidenceGradeTag {
        match g {
            EvidenceGrade::E0 => EvidenceGradeTag::E0,
            EvidenceGrade::E1 => EvidenceGradeTag::E1,
            EvidenceGrade::E2 => EvidenceGradeTag::E2,
            EvidenceGrade::E3 => EvidenceGradeTag::E3,
        }
    }
    pub fn to_grade(self) -> EvidenceGrade {
        match self {
            EvidenceGradeTag::E0 => EvidenceGrade::E0,
            EvidenceGradeTag::E1 => EvidenceGrade::E1,
            EvidenceGradeTag::E2 => EvidenceGrade::E2,
            EvidenceGradeTag::E3 => EvidenceGrade::E3,
        }
    }
    pub fn rank(self) -> u8 {
        grade_rank(&self.to_grade())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PriceDeclaration {
    pub executor_id: String,
    pub feature_hash: String,
    pub declared_price_units: u64,
    pub evidence_grade: EvidenceGradeTag,
    pub scope: EconomyScope,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutorAttributionLedger {
    /// All declarations per feature_hash, append-only, in record order.
    declarations: BTreeMap<String, Vec<PriceDeclaration>>,
}

#[derive(Debug, Error, PartialEq, Eq, Clone)]
pub enum AttributionError {
    #[error("empty executor_id")]
    EmptyExecutorId,
    #[error("empty feature_hash")]
    EmptyFeatureHash,
    #[error("duplicate declaration from executor `{executor_id}` for feature `{feature_hash}`")]
    DuplicateDeclaration {
        executor_id: String,
        feature_hash: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SelectionDecision {
    Selected {
        executor_id: String,
        declared_price_units: u64,
        evidence_grade: EvidenceGradeTag,
    },
    AllBelowThreshold {
        threshold: EvidenceGradeTag,
        rejected_count: usize,
    },
    NoDeclarations,
}

impl ExecutorAttributionLedger {
    pub fn new() -> Self {
        Self::default()
    }

    /// Append a declaration. One `(executor_id, feature_hash)` pair may
    /// appear at most once: re-declaring is rejected to prevent price
    /// revisions after inspection.
    pub fn record(&mut self, decl: PriceDeclaration) -> Result<(), AttributionError> {
        if decl.executor_id.is_empty() {
            return Err(AttributionError::EmptyExecutorId);
        }
        if decl.feature_hash.is_empty() {
            return Err(AttributionError::EmptyFeatureHash);
        }
        let bucket = self
            .declarations
            .entry(decl.feature_hash.clone())
            .or_default();
        if bucket.iter().any(|d| d.executor_id == decl.executor_id) {
            return Err(AttributionError::DuplicateDeclaration {
                executor_id: decl.executor_id.clone(),
                feature_hash: decl.feature_hash.clone(),
            });
        }
        bucket.push(decl);
        Ok(())
    }

    pub fn declarations_for(&self, feature_hash: &str) -> &[PriceDeclaration] {
        self.declarations
            .get(feature_hash)
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }

    /// Pick the cheapest declaration at-or-above `min_grade`. Ties on
    /// price break by `(grade DESC, executor_id ASC)` — higher evidence
    /// grade wins the tie, then lex smallest for determinism.
    pub fn select_mint_price(
        &self,
        feature_hash: &str,
        min_grade: EvidenceGradeTag,
    ) -> SelectionDecision {
        let decls = self.declarations_for(feature_hash);
        if decls.is_empty() {
            return SelectionDecision::NoDeclarations;
        }
        let min_rank = min_grade.rank();
        let qualifying: Vec<&PriceDeclaration> = decls
            .iter()
            .filter(|d| d.evidence_grade.rank() >= min_rank)
            .collect();
        if qualifying.is_empty() {
            return SelectionDecision::AllBelowThreshold {
                threshold: min_grade,
                rejected_count: decls.len(),
            };
        }
        let winner = qualifying
            .into_iter()
            .min_by(|a, b| {
                a.declared_price_units
                    .cmp(&b.declared_price_units)
                    .then(b.evidence_grade.rank().cmp(&a.evidence_grade.rank()))
                    .then(a.executor_id.cmp(&b.executor_id))
            })
            .expect("non-empty");
        SelectionDecision::Selected {
            executor_id: winner.executor_id.clone(),
            declared_price_units: winner.declared_price_units,
            evidence_grade: winner.evidence_grade,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decl(
        exec: &str,
        feat: &str,
        price: u64,
        g: EvidenceGradeTag,
        scope: EconomyScope,
    ) -> PriceDeclaration {
        PriceDeclaration {
            executor_id: exec.into(),
            feature_hash: feat.into(),
            declared_price_units: price,
            evidence_grade: g,
            scope,
        }
    }

    #[test]
    fn h8_single_declaration_selected() {
        let mut led = ExecutorAttributionLedger::new();
        led.record(decl(
            "claude",
            "f1",
            500,
            EvidenceGradeTag::E2,
            EconomyScope::Required,
        ))
        .unwrap();
        match led.select_mint_price("f1", EvidenceGradeTag::E1) {
            SelectionDecision::Selected {
                executor_id,
                declared_price_units,
                evidence_grade,
            } => {
                assert_eq!(executor_id, "claude");
                assert_eq!(declared_price_units, 500);
                assert_eq!(evidence_grade, EvidenceGradeTag::E2);
            }
            other => panic!("expected Selected, got {:?}", other),
        }
    }

    #[test]
    fn h8_cheapest_among_qualifying_wins() {
        let mut led = ExecutorAttributionLedger::new();
        led.record(decl(
            "a",
            "f",
            900,
            EvidenceGradeTag::E3,
            EconomyScope::Required,
        ))
        .unwrap();
        led.record(decl(
            "b",
            "f",
            500,
            EvidenceGradeTag::E2,
            EconomyScope::Required,
        ))
        .unwrap();
        led.record(decl(
            "c",
            "f",
            700,
            EvidenceGradeTag::E2,
            EconomyScope::Required,
        ))
        .unwrap();
        match led.select_mint_price("f", EvidenceGradeTag::E2) {
            SelectionDecision::Selected {
                executor_id,
                declared_price_units,
                ..
            } => {
                assert_eq!(executor_id, "b");
                assert_eq!(declared_price_units, 500);
            }
            other => panic!("got {:?}", other),
        }
    }

    #[test]
    fn h8_below_threshold_ignored_even_if_cheaper() {
        let mut led = ExecutorAttributionLedger::new();
        // Cheapest declaration is E0 (unverified) — must be ignored.
        led.record(decl(
            "cheat",
            "f",
            1,
            EvidenceGradeTag::E0,
            EconomyScope::Required,
        ))
        .unwrap();
        led.record(decl(
            "honest",
            "f",
            500,
            EvidenceGradeTag::E2,
            EconomyScope::Required,
        ))
        .unwrap();
        match led.select_mint_price("f", EvidenceGradeTag::E2) {
            SelectionDecision::Selected {
                executor_id,
                declared_price_units,
                ..
            } => {
                assert_eq!(executor_id, "honest");
                assert_eq!(declared_price_units, 500);
            }
            other => panic!("got {:?}", other),
        }
    }

    #[test]
    fn h8_all_below_threshold_rejected() {
        let mut led = ExecutorAttributionLedger::new();
        led.record(decl(
            "a",
            "f",
            100,
            EvidenceGradeTag::E0,
            EconomyScope::MetaOnly,
        ))
        .unwrap();
        led.record(decl(
            "b",
            "f",
            200,
            EvidenceGradeTag::E1,
            EconomyScope::MetaOnly,
        ))
        .unwrap();
        match led.select_mint_price("f", EvidenceGradeTag::E2) {
            SelectionDecision::AllBelowThreshold {
                threshold,
                rejected_count,
            } => {
                assert_eq!(threshold, EvidenceGradeTag::E2);
                assert_eq!(rejected_count, 2);
            }
            other => panic!("got {:?}", other),
        }
    }

    #[test]
    fn h8_no_declarations_yields_no_declarations() {
        let led = ExecutorAttributionLedger::new();
        assert!(matches!(
            led.select_mint_price("ghost", EvidenceGradeTag::E1),
            SelectionDecision::NoDeclarations
        ));
    }

    #[test]
    fn h8_price_tie_prefers_higher_grade() {
        let mut led = ExecutorAttributionLedger::new();
        led.record(decl(
            "a",
            "f",
            500,
            EvidenceGradeTag::E2,
            EconomyScope::Required,
        ))
        .unwrap();
        led.record(decl(
            "b",
            "f",
            500,
            EvidenceGradeTag::E3,
            EconomyScope::Required,
        ))
        .unwrap();
        match led.select_mint_price("f", EvidenceGradeTag::E2) {
            SelectionDecision::Selected {
                executor_id,
                evidence_grade,
                ..
            } => {
                assert_eq!(executor_id, "b");
                assert_eq!(evidence_grade, EvidenceGradeTag::E3);
            }
            other => panic!("got {:?}", other),
        }
    }

    #[test]
    fn h8_price_and_grade_tie_prefers_lex_smaller_id() {
        let mut led = ExecutorAttributionLedger::new();
        led.record(decl(
            "zed",
            "f",
            500,
            EvidenceGradeTag::E2,
            EconomyScope::Required,
        ))
        .unwrap();
        led.record(decl(
            "alpha",
            "f",
            500,
            EvidenceGradeTag::E2,
            EconomyScope::Required,
        ))
        .unwrap();
        match led.select_mint_price("f", EvidenceGradeTag::E2) {
            SelectionDecision::Selected { executor_id, .. } => {
                assert_eq!(executor_id, "alpha");
            }
            other => panic!("got {:?}", other),
        }
    }

    #[test]
    fn h8_duplicate_declaration_rejected() {
        let mut led = ExecutorAttributionLedger::new();
        led.record(decl(
            "a",
            "f",
            100,
            EvidenceGradeTag::E2,
            EconomyScope::Required,
        ))
        .unwrap();
        let err = led
            .record(decl(
                "a",
                "f",
                50,
                EvidenceGradeTag::E3,
                EconomyScope::Required,
            ))
            .unwrap_err();
        assert!(matches!(err, AttributionError::DuplicateDeclaration { .. }));
    }

    #[test]
    fn h8_empty_executor_rejected() {
        let mut led = ExecutorAttributionLedger::new();
        let err = led
            .record(decl(
                "",
                "f",
                100,
                EvidenceGradeTag::E2,
                EconomyScope::Required,
            ))
            .unwrap_err();
        assert!(matches!(err, AttributionError::EmptyExecutorId));
    }

    #[test]
    fn h8_empty_feature_hash_rejected() {
        let mut led = ExecutorAttributionLedger::new();
        let err = led
            .record(decl(
                "a",
                "",
                100,
                EvidenceGradeTag::E2,
                EconomyScope::Required,
            ))
            .unwrap_err();
        assert!(matches!(err, AttributionError::EmptyFeatureHash));
    }

    #[test]
    fn h8_declarations_for_returns_in_record_order() {
        let mut led = ExecutorAttributionLedger::new();
        led.record(decl(
            "a",
            "f",
            100,
            EvidenceGradeTag::E2,
            EconomyScope::Required,
        ))
        .unwrap();
        led.record(decl(
            "b",
            "f",
            200,
            EvidenceGradeTag::E2,
            EconomyScope::Required,
        ))
        .unwrap();
        let ds = led.declarations_for("f");
        assert_eq!(ds.len(), 2);
        assert_eq!(ds[0].executor_id, "a");
        assert_eq!(ds[1].executor_id, "b");
    }

    #[test]
    fn h8_grade_rank_ordering() {
        assert!(grade_rank(&EvidenceGrade::E0) < grade_rank(&EvidenceGrade::E1));
        assert!(grade_rank(&EvidenceGrade::E1) < grade_rank(&EvidenceGrade::E2));
        assert!(grade_rank(&EvidenceGrade::E2) < grade_rank(&EvidenceGrade::E3));
    }

    #[test]
    fn h8_tag_grade_roundtrip() {
        for g in [
            EvidenceGrade::E0,
            EvidenceGrade::E1,
            EvidenceGrade::E2,
            EvidenceGrade::E3,
        ] {
            let tag = EvidenceGradeTag::from_grade(&g);
            assert_eq!(tag.to_grade(), g);
        }
    }

    #[test]
    fn h8_serde_roundtrip_ledger() {
        let mut led = ExecutorAttributionLedger::new();
        led.record(decl(
            "a",
            "f",
            500,
            EvidenceGradeTag::E2,
            EconomyScope::Required,
        ))
        .unwrap();
        let j = serde_json::to_string(&led).unwrap();
        let back: ExecutorAttributionLedger = serde_json::from_str(&j).unwrap();
        assert_eq!(back, led);
    }

    #[test]
    fn h8_cross_rail_attribution_coexists() {
        let mut led = ExecutorAttributionLedger::new();
        led.record(decl(
            "a",
            "f",
            500,
            EvidenceGradeTag::E2,
            EconomyScope::Required,
        ))
        .unwrap();
        led.record(decl(
            "b",
            "f",
            0,
            EvidenceGradeTag::E2,
            EconomyScope::MetaOnly,
        ))
        .unwrap();
        // Both rails coexist in the same bucket; selector picks the min
        // qualifying regardless of scope — caller is responsible for
        // filtering by scope when the mint is rail-specific.
        match led.select_mint_price("f", EvidenceGradeTag::E2) {
            SelectionDecision::Selected {
                executor_id,
                declared_price_units,
                ..
            } => {
                assert_eq!(executor_id, "b");
                assert_eq!(declared_price_units, 0);
            }
            other => panic!("got {:?}", other),
        }
    }
}
