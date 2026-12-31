//! Phase 0d.4 — Two-model quorum + divergence detector.
//!
//! Given the same freeform prompt, two independent models each produce a
//! [`GoalSpec`]. Admission requires that every model that produced a valid
//! spec agrees on the semantic content — verb, scope, title, reason, args,
//! and catalog_hash. Per-request fields (nonce, epoch, confirm_token) are
//! excluded from the comparison because their generation is non-deterministic
//! across models.
//!
//! Fail-closed semantics:
//!   * Any model whose spec fails [`validate_goal_spec`] is dropped. If fewer
//!     than `required_quorum` candidates remain, the quorum is rejected with
//!     `InvalidAll`.
//!   * If the remaining valid candidates disagree on any normative field, the
//!     quorum returns `Divergent` with the exact list of differing fields.
//!     The disambiguation path (0d.20) consumes this report.

use crate::goal_spec::{validate as validate_goal_spec, GoalSpec, GoalSpecError};
use crate::verb_catalog::ExtensionRegistry;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Quorum configuration. A sensible default is 2-of-2.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuorumConfig {
    /// Minimum number of *validated* candidates required. If fewer candidates
    /// pass [`validate_goal_spec`], the quorum returns `InvalidAll`.
    pub required_quorum: usize,
}

impl Default for QuorumConfig {
    fn default() -> Self {
        Self { required_quorum: 2 }
    }
}

/// One model's candidate spec for a prompt.
#[derive(Debug, Clone)]
pub struct ModelCandidate {
    pub model_id: String,
    pub goal_spec: GoalSpec,
}

/// Result of evaluating the quorum over N candidates.
#[derive(Debug, Clone)]
pub enum QuorumOutcome {
    /// All validated candidates agree. The normalized spec is the authority-
    /// ready payload.
    Accepted {
        spec: GoalSpec,
        contributing_models: Vec<String>,
    },
    /// Validated candidates disagree on at least one normative field.
    Divergent(DivergenceReport),
    /// Fewer than `required_quorum` candidates validated.
    InvalidAll {
        required: usize,
        got: usize,
        errors: BTreeMap<String, GoalSpecError>,
    },
}

/// Divergence diagnostic. Lists the fields that differed and the per-model
/// values that caused the split.
#[derive(Debug, Clone)]
pub struct DivergenceReport {
    pub differing_fields: BTreeSet<DivergenceField>,
    pub per_model: BTreeMap<String, GoalSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum DivergenceField {
    Verb,
    Scope,
    Title,
    Reason,
    Args,
    CatalogHash,
    GoalSpecVersion,
}

/// Evaluate the quorum. Fail-closed on every negative branch.
pub fn evaluate_quorum(
    candidates: &[ModelCandidate],
    cfg: &QuorumConfig,
    registry: Option<&ExtensionRegistry>,
) -> QuorumOutcome {
    let mut valid: Vec<&ModelCandidate> = Vec::new();
    let mut errors: BTreeMap<String, GoalSpecError> = BTreeMap::new();

    for c in candidates {
        match validate_goal_spec(&c.goal_spec, registry) {
            Ok(()) => valid.push(c),
            Err(e) => {
                errors.insert(c.model_id.clone(), e);
            }
        }
    }

    if valid.len() < cfg.required_quorum {
        return QuorumOutcome::InvalidAll {
            required: cfg.required_quorum,
            got: valid.len(),
            errors,
        };
    }

    // Compare each validated candidate against the first on the normative
    // fields. Any mismatch accumulates into the divergence report.
    let first = valid[0];
    let mut differing: BTreeSet<DivergenceField> = BTreeSet::new();
    for other in &valid[1..] {
        if first.goal_spec.verb != other.goal_spec.verb {
            differing.insert(DivergenceField::Verb);
        }
        if first.goal_spec.scope != other.goal_spec.scope {
            differing.insert(DivergenceField::Scope);
        }
        if first.goal_spec.title != other.goal_spec.title {
            differing.insert(DivergenceField::Title);
        }
        if first.goal_spec.reason != other.goal_spec.reason {
            differing.insert(DivergenceField::Reason);
        }
        if first.goal_spec.args != other.goal_spec.args {
            differing.insert(DivergenceField::Args);
        }
        if first.goal_spec.catalog_hash != other.goal_spec.catalog_hash {
            differing.insert(DivergenceField::CatalogHash);
        }
        if first.goal_spec.goal_spec_version != other.goal_spec.goal_spec_version {
            differing.insert(DivergenceField::GoalSpecVersion);
        }
    }

    if !differing.is_empty() {
        let per_model = valid
            .iter()
            .map(|c| (c.model_id.clone(), c.goal_spec.clone()))
            .collect();
        return QuorumOutcome::Divergent(DivergenceReport {
            differing_fields: differing,
            per_model,
        });
    }

    let contributing = valid.iter().map(|c| c.model_id.clone()).collect();
    QuorumOutcome::Accepted {
        spec: first.goal_spec.clone(),
        contributing_models: contributing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goal_spec::GOAL_SPEC_VERSION;
    use crate::verb_catalog::{catalog_v1_hash, VerbId};

    fn canonical(verb: VerbId) -> GoalSpec {
        GoalSpec {
            goal_spec_version: GOAL_SPEC_VERSION,
            catalog_hash: hex::encode(catalog_v1_hash()),
            verb,
            scope: "implementation".into(),
            title: "do the thing".into(),
            reason: None,
            args: BTreeMap::new(),
            confirm_token: None,
            nonce: hex::encode([1u8; 16]),
            epoch: 0,
        }
    }

    #[test]
    fn matching_pair_accepted() {
        let a = ModelCandidate {
            model_id: "claude".into(),
            goal_spec: canonical(VerbId::AuthorityResolve),
        };
        let b = ModelCandidate {
            model_id: "codex".into(),
            goal_spec: canonical(VerbId::AuthorityResolve),
        };
        let out = evaluate_quorum(&[a, b], &QuorumConfig::default(), None);
        match out {
            QuorumOutcome::Accepted {
                contributing_models,
                ..
            } => {
                assert_eq!(contributing_models.len(), 2);
            }
            o => panic!("expected Accepted, got {o:?}"),
        }
    }

    #[test]
    fn divergent_verb_rejected() {
        let a = ModelCandidate {
            model_id: "claude".into(),
            goal_spec: canonical(VerbId::AuthorityResolve),
        };
        let b = ModelCandidate {
            model_id: "codex".into(),
            goal_spec: canonical(VerbId::AuthorityResolveWithBudget),
        };
        let out = evaluate_quorum(&[a, b], &QuorumConfig::default(), None);
        match out {
            QuorumOutcome::Divergent(d) => {
                assert!(d.differing_fields.contains(&DivergenceField::Verb));
            }
            o => panic!("expected Divergent, got {o:?}"),
        }
    }

    #[test]
    fn divergent_scope_and_title_both_reported() {
        let mut a_spec = canonical(VerbId::AuthorityResolve);
        a_spec.scope = "settlement".into();
        a_spec.title = "a".into();
        let mut b_spec = canonical(VerbId::AuthorityResolve);
        b_spec.scope = "implementation".into();
        b_spec.title = "b".into();
        let a = ModelCandidate {
            model_id: "claude".into(),
            goal_spec: a_spec,
        };
        let b = ModelCandidate {
            model_id: "codex".into(),
            goal_spec: b_spec,
        };
        let out = evaluate_quorum(&[a, b], &QuorumConfig::default(), None);
        match out {
            QuorumOutcome::Divergent(d) => {
                assert!(d.differing_fields.contains(&DivergenceField::Scope));
                assert!(d.differing_fields.contains(&DivergenceField::Title));
            }
            _ => panic!("expected Divergent"),
        }
    }

    #[test]
    fn invalid_candidate_dropped_and_quorum_short() {
        let mut bad_spec = canonical(VerbId::AuthorityResolve);
        bad_spec.catalog_hash = "deadbeef".into();
        let good_spec = canonical(VerbId::AuthorityResolve);
        let a = ModelCandidate {
            model_id: "claude".into(),
            goal_spec: bad_spec,
        };
        let b = ModelCandidate {
            model_id: "codex".into(),
            goal_spec: good_spec,
        };
        let out = evaluate_quorum(&[a, b], &QuorumConfig::default(), None);
        match out {
            QuorumOutcome::InvalidAll {
                required,
                got,
                errors,
            } => {
                assert_eq!(required, 2);
                assert_eq!(got, 1);
                assert!(errors.contains_key("claude"));
            }
            _ => panic!("expected InvalidAll"),
        }
    }

    #[test]
    fn nonce_difference_does_not_diverge() {
        let mut a_spec = canonical(VerbId::AuthorityResolve);
        a_spec.nonce = hex::encode([1u8; 16]);
        let mut b_spec = canonical(VerbId::AuthorityResolve);
        b_spec.nonce = hex::encode([2u8; 16]);
        let out = evaluate_quorum(
            &[
                ModelCandidate {
                    model_id: "claude".into(),
                    goal_spec: a_spec,
                },
                ModelCandidate {
                    model_id: "codex".into(),
                    goal_spec: b_spec,
                },
            ],
            &QuorumConfig::default(),
            None,
        );
        assert!(matches!(out, QuorumOutcome::Accepted { .. }));
    }

    #[test]
    fn args_difference_reported() {
        let mut a_spec = canonical(VerbId::AuthorityResolve);
        a_spec
            .args
            .insert("k".into(), serde_json::json!("v-a"));
        let mut b_spec = canonical(VerbId::AuthorityResolve);
        b_spec
            .args
            .insert("k".into(), serde_json::json!("v-b"));
        let out = evaluate_quorum(
            &[
                ModelCandidate {
                    model_id: "claude".into(),
                    goal_spec: a_spec,
                },
                ModelCandidate {
                    model_id: "codex".into(),
                    goal_spec: b_spec,
                },
            ],
            &QuorumConfig::default(),
            None,
        );
        match out {
            QuorumOutcome::Divergent(d) => {
                assert!(d.differing_fields.contains(&DivergenceField::Args));
            }
            _ => panic!("expected Divergent on args"),
        }
    }

    #[test]
    fn empty_candidate_list_invalid() {
        let out = evaluate_quorum(&[], &QuorumConfig::default(), None);
        match out {
            QuorumOutcome::InvalidAll { required, got, .. } => {
                assert_eq!(required, 2);
                assert_eq!(got, 0);
            }
            _ => panic!("expected InvalidAll"),
        }
    }

    #[test]
    fn three_models_two_agree_still_divergent() {
        // Quorum is strict: any disagreement among validated candidates is
        // divergence. "Two agree out of three" is NOT accepted — that would
        // allow a single compromised model to force a decision.
        let good = canonical(VerbId::AuthorityResolve);
        let mut bad = canonical(VerbId::AuthorityResolveWithBudget);
        bad.title = "diff".into();
        let out = evaluate_quorum(
            &[
                ModelCandidate {
                    model_id: "a".into(),
                    goal_spec: good.clone(),
                },
                ModelCandidate {
                    model_id: "b".into(),
                    goal_spec: good,
                },
                ModelCandidate {
                    model_id: "c".into(),
                    goal_spec: bad,
                },
            ],
            &QuorumConfig {
                required_quorum: 2,
            },
            None,
        );
        assert!(matches!(out, QuorumOutcome::Divergent(_)));
    }
}
