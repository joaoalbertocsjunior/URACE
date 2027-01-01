//! H5 — N-ary executor chaining across lifecycle stages.
//!
//! An executor can be:
//!   - `chained_with`: run in parallel with peers at the **same** stage
//!     (fan-out for breadth/consensus).
//!   - `chained_by`: fed by another executor at an **earlier** stage
//!     (pipeline).
//!
//! Lifecycle stages are totally ordered:
//!     `Plan < Draft < Critique < Refine < Ship`
//!
//! A valid `ChainSpec` compiles into a `DispatchPlan`: ordered stages,
//! each with a parallel group of executors. The caller owns dispatch and
//! inter-stage data piping; this module only answers "is this chain
//! well-formed, and in what order should it run?".
//!
//! Pure-policy: no I/O. Validation is O(E + N^2) in roster size for the
//! peer-cycle check; both sides are bounded by config, so growth is
//! constant per-test.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

use crate::executor_roster::ExecutorRosterConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum LifecycleStage {
    Plan = 0,
    Draft = 1,
    Critique = 2,
    Refine = 3,
    Ship = 4,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChainNode {
    pub executor_id: String,
    pub stage: LifecycleStage,
    /// Peer executors at the same stage; all run in parallel.
    pub chained_with: Vec<String>,
    /// Upstream executor whose output feeds this one. Must be at a
    /// strictly earlier stage.
    pub chained_by: Option<String>,
}

impl Default for ChainNode {
    fn default() -> Self {
        ChainNode {
            executor_id: String::new(),
            stage: LifecycleStage::Draft,
            chained_with: Vec::new(),
            chained_by: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChainSpec {
    pub nodes: Vec<ChainNode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DispatchGroup {
    pub stage: LifecycleStage,
    /// Executor ids to dispatch in parallel at this stage, deterministic
    /// order (sorted).
    pub parallel: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DispatchPlan {
    pub groups: Vec<DispatchGroup>,
}

#[derive(Debug, Error, PartialEq, Eq, Clone)]
pub enum ChainError {
    #[error("chain is empty")]
    Empty,
    #[error("executor `{id}` referenced in chain does not exist in roster")]
    UnknownExecutor { id: String },
    #[error("executor `{id}` in chain is disabled in roster")]
    DisabledExecutor { id: String },
    #[error("duplicate executor id `{id}` in chain")]
    DuplicateId { id: String },
    #[error("executor `{id}` lists self in chained_with")]
    SelfPeer { id: String },
    #[error("executor `{a}` peers with `{b}` at a different stage")]
    PeerStageMismatch { a: String, b: String },
    #[error("executor `{a}` peers with `{b}` but `{b}` does not peer back with `{a}`")]
    AsymmetricPeer { a: String, b: String },
    #[error("executor `{a}` chained_by `{b}` must be at an earlier stage")]
    ChainedByNotEarlier { a: String, b: String },
}

impl ChainSpec {
    pub fn compile(&self, roster: &ExecutorRosterConfig) -> Result<DispatchPlan, ChainError> {
        if self.nodes.is_empty() {
            return Err(ChainError::Empty);
        }

        // Build id → (stage, node) lookup, enforce dedup + roster presence.
        let mut by_id: BTreeMap<&str, &ChainNode> = BTreeMap::new();
        for n in &self.nodes {
            if by_id.insert(n.executor_id.as_str(), n).is_some() {
                return Err(ChainError::DuplicateId {
                    id: n.executor_id.clone(),
                });
            }
            let Some(entry) = roster.find(&n.executor_id) else {
                return Err(ChainError::UnknownExecutor {
                    id: n.executor_id.clone(),
                });
            };
            if !entry.enabled {
                return Err(ChainError::DisabledExecutor {
                    id: n.executor_id.clone(),
                });
            }
        }

        // Validate peers: same stage, symmetric, non-self.
        for n in &self.nodes {
            for p in &n.chained_with {
                if p == &n.executor_id {
                    return Err(ChainError::SelfPeer {
                        id: n.executor_id.clone(),
                    });
                }
                let Some(peer) = by_id.get(p.as_str()) else {
                    return Err(ChainError::UnknownExecutor { id: p.clone() });
                };
                if peer.stage != n.stage {
                    return Err(ChainError::PeerStageMismatch {
                        a: n.executor_id.clone(),
                        b: p.clone(),
                    });
                }
                if !peer.chained_with.iter().any(|q| q == &n.executor_id) {
                    return Err(ChainError::AsymmetricPeer {
                        a: n.executor_id.clone(),
                        b: p.clone(),
                    });
                }
            }
            if let Some(up) = &n.chained_by {
                let Some(upnode) = by_id.get(up.as_str()) else {
                    return Err(ChainError::UnknownExecutor { id: up.clone() });
                };
                if upnode.stage >= n.stage {
                    return Err(ChainError::ChainedByNotEarlier {
                        a: n.executor_id.clone(),
                        b: up.clone(),
                    });
                }
            }
        }

        // Group by stage in order.
        let mut buckets: BTreeMap<LifecycleStage, BTreeSet<String>> = BTreeMap::new();
        for n in &self.nodes {
            buckets
                .entry(n.stage)
                .or_default()
                .insert(n.executor_id.clone());
        }

        let groups = buckets
            .into_iter()
            .map(|(stage, ids)| DispatchGroup {
                stage,
                parallel: ids.into_iter().collect(),
            })
            .collect();
        Ok(DispatchPlan { groups })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::executor_roster::ExecutorEntry;

    fn entry(id: &str, enabled: bool) -> ExecutorEntry {
        ExecutorEntry {
            id: id.into(),
            adapter: "x".into(),
            enabled,
            ..Default::default()
        }
    }

    fn node(id: &str, stage: LifecycleStage, with: &[&str], by: Option<&str>) -> ChainNode {
        ChainNode {
            executor_id: id.into(),
            stage,
            chained_with: with.iter().map(|s| (*s).into()).collect(),
            chained_by: by.map(|s| s.into()),
        }
    }

    fn roster(ids: &[&str]) -> ExecutorRosterConfig {
        ExecutorRosterConfig {
            entries: ids.iter().map(|id| entry(id, true)).collect(),
        }
    }

    #[test]
    fn h5_single_node_compiles() {
        let r = roster(&["a"]);
        let spec = ChainSpec {
            nodes: vec![node("a", LifecycleStage::Draft, &[], None)],
        };
        let plan = spec.compile(&r).unwrap();
        assert_eq!(plan.groups.len(), 1);
        assert_eq!(plan.groups[0].stage, LifecycleStage::Draft);
        assert_eq!(plan.groups[0].parallel, vec!["a"]);
    }

    #[test]
    fn h5_two_peers_same_stage_group() {
        let r = roster(&["a", "b"]);
        let spec = ChainSpec {
            nodes: vec![
                node("a", LifecycleStage::Draft, &["b"], None),
                node("b", LifecycleStage::Draft, &["a"], None),
            ],
        };
        let plan = spec.compile(&r).unwrap();
        assert_eq!(plan.groups.len(), 1);
        assert_eq!(plan.groups[0].parallel, vec!["a", "b"]);
    }

    #[test]
    fn h5_two_stage_pipeline() {
        let r = roster(&["p", "d"]);
        let spec = ChainSpec {
            nodes: vec![
                node("p", LifecycleStage::Plan, &[], None),
                node("d", LifecycleStage::Draft, &[], Some("p")),
            ],
        };
        let plan = spec.compile(&r).unwrap();
        assert_eq!(plan.groups.len(), 2);
        assert_eq!(plan.groups[0].stage, LifecycleStage::Plan);
        assert_eq!(plan.groups[1].stage, LifecycleStage::Draft);
    }

    #[test]
    fn h5_empty_chain_rejected() {
        let r = roster(&["a"]);
        let spec = ChainSpec::default();
        assert!(matches!(spec.compile(&r), Err(ChainError::Empty)));
    }

    #[test]
    fn h5_duplicate_id_rejected() {
        let r = roster(&["a"]);
        let spec = ChainSpec {
            nodes: vec![
                node("a", LifecycleStage::Draft, &[], None),
                node("a", LifecycleStage::Critique, &[], None),
            ],
        };
        assert!(matches!(
            spec.compile(&r),
            Err(ChainError::DuplicateId { .. })
        ));
    }

    #[test]
    fn h5_unknown_executor_rejected() {
        let r = roster(&["a"]);
        let spec = ChainSpec {
            nodes: vec![node("ghost", LifecycleStage::Draft, &[], None)],
        };
        assert!(matches!(
            spec.compile(&r),
            Err(ChainError::UnknownExecutor { .. })
        ));
    }

    #[test]
    fn h5_disabled_executor_rejected() {
        let r = ExecutorRosterConfig {
            entries: vec![entry("a", false), entry("b", true)],
        };
        let spec = ChainSpec {
            nodes: vec![node("a", LifecycleStage::Draft, &[], None)],
        };
        assert!(matches!(
            spec.compile(&r),
            Err(ChainError::DisabledExecutor { .. })
        ));
    }

    #[test]
    fn h5_self_peer_rejected() {
        let r = roster(&["a"]);
        let spec = ChainSpec {
            nodes: vec![node("a", LifecycleStage::Draft, &["a"], None)],
        };
        assert!(matches!(spec.compile(&r), Err(ChainError::SelfPeer { .. })));
    }

    #[test]
    fn h5_peer_stage_mismatch_rejected() {
        let r = roster(&["a", "b"]);
        let spec = ChainSpec {
            nodes: vec![
                node("a", LifecycleStage::Draft, &["b"], None),
                node("b", LifecycleStage::Critique, &["a"], None),
            ],
        };
        assert!(matches!(
            spec.compile(&r),
            Err(ChainError::PeerStageMismatch { .. })
        ));
    }

    #[test]
    fn h5_asymmetric_peer_rejected() {
        let r = roster(&["a", "b"]);
        let spec = ChainSpec {
            nodes: vec![
                node("a", LifecycleStage::Draft, &["b"], None),
                node("b", LifecycleStage::Draft, &[], None),
            ],
        };
        assert!(matches!(
            spec.compile(&r),
            Err(ChainError::AsymmetricPeer { .. })
        ));
    }

    #[test]
    fn h5_chained_by_not_earlier_rejected() {
        let r = roster(&["a", "b"]);
        let spec = ChainSpec {
            nodes: vec![
                node("a", LifecycleStage::Critique, &[], None),
                node("b", LifecycleStage::Draft, &[], Some("a")),
            ],
        };
        assert!(matches!(
            spec.compile(&r),
            Err(ChainError::ChainedByNotEarlier { .. })
        ));
    }

    #[test]
    fn h5_chained_by_same_stage_rejected() {
        let r = roster(&["a", "b"]);
        let spec = ChainSpec {
            nodes: vec![
                node("a", LifecycleStage::Draft, &[], None),
                node("b", LifecycleStage::Draft, &[], Some("a")),
            ],
        };
        assert!(matches!(
            spec.compile(&r),
            Err(ChainError::ChainedByNotEarlier { .. })
        ));
    }

    #[test]
    fn h5_full_five_stage_chain() {
        let r = roster(&["p", "d1", "d2", "c", "r", "s"]);
        let spec = ChainSpec {
            nodes: vec![
                node("p", LifecycleStage::Plan, &[], None),
                node("d1", LifecycleStage::Draft, &["d2"], Some("p")),
                node("d2", LifecycleStage::Draft, &["d1"], Some("p")),
                node("c", LifecycleStage::Critique, &[], Some("d1")),
                node("r", LifecycleStage::Refine, &[], Some("c")),
                node("s", LifecycleStage::Ship, &[], Some("r")),
            ],
        };
        let plan = spec.compile(&r).unwrap();
        assert_eq!(plan.groups.len(), 5);
        assert_eq!(plan.groups[0].stage, LifecycleStage::Plan);
        assert_eq!(plan.groups[1].parallel, vec!["d1", "d2"]);
        assert_eq!(plan.groups[4].stage, LifecycleStage::Ship);
    }

    #[test]
    fn h5_serde_roundtrip_chainspec() {
        let spec = ChainSpec {
            nodes: vec![node("a", LifecycleStage::Plan, &[], None)],
        };
        let j = serde_json::to_string(&spec).unwrap();
        let back: ChainSpec = serde_json::from_str(&j).unwrap();
        assert_eq!(back, spec);
    }
}
