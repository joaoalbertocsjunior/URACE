//! Phase 0d.11 — Constraint satisfaction + DAG caps for multi-intent plans.
//!
//! The splitter (0d.6) can emit many intents per prompt. Before the plan reaches
//! the authority gate, two orthogonal checks run:
//!
//! 1. **Pairwise / global constraints** — rule out semantically forbidden
//!    combinations (e.g. mint + burn of the same token in one plan, two
//!    irreversible writes to the same target, an unbounded number of
//!    irreversible writes).
//! 2. **DAG caps** — when intents form a dependency graph, bound the graph's
//!    node count, edge count, depth, and detect cycles. Keeps parse-time cost
//!    bounded and prevents fan-out DoS.
//!
//! Both layers fail-closed with typed errors; no silent coercion.

use crate::goal_spec::GoalSpec;
use crate::verb_catalog::{spec as v1_spec, VerbClass, VerbId};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Debug, thiserror::Error, PartialEq, Clone)]
pub enum ConstraintError {
    #[error("two writes target the same resource ({crate_name}::{target}) in one plan")]
    DoubleWrite {
        crate_name: &'static str,
        target: String,
    },
    #[error("plan contains both mint and burn of token '{token}' without governance anchor")]
    MintBurnCollision { token: String },
    #[error("too many irreversible writes: limit={limit} found={found}")]
    TooManyIrreversibleWrites { limit: usize, found: usize },
    #[error("constraint '{name}' rejected: {reason}")]
    Rule { name: &'static str, reason: String },
}

pub trait Constraint {
    fn name(&self) -> &'static str;
    fn check(&self, intents: &[GoalSpec]) -> Result<(), ConstraintError>;
}

/// Evaluate a list of constraints in order. First error wins (fail-fast).
pub fn evaluate(
    constraints: &[&dyn Constraint],
    intents: &[GoalSpec],
) -> Result<(), ConstraintError> {
    for c in constraints {
        c.check(intents)?;
    }
    Ok(())
}

/// Reject two write-class intents targeting the same `(owner_crate, args.target)` key.
pub struct NoDoubleWriteSameTarget;

impl Constraint for NoDoubleWriteSameTarget {
    fn name(&self) -> &'static str {
        "NoDoubleWriteSameTarget"
    }

    fn check(&self, intents: &[GoalSpec]) -> Result<(), ConstraintError> {
        let mut seen: BTreeMap<(&'static str, String), usize> = BTreeMap::new();
        for g in intents {
            let s = match v1_spec(g.verb) {
                Some(s) => s,
                None => continue,
            };
            if !matches!(
                s.class,
                VerbClass::WriteReversible | VerbClass::WriteIrreversible
            ) {
                continue;
            }
            let target = target_key(&g.args).unwrap_or_default();
            let key = (s.owner_crate, target.clone());
            if seen.contains_key(&key) {
                return Err(ConstraintError::DoubleWrite {
                    crate_name: s.owner_crate,
                    target,
                });
            }
            seen.insert(key, 1);
        }
        Ok(())
    }
}

/// Reject plans that both mint and burn the same token in one dispatch.
pub struct NoMintAndBurnSameToken;

impl Constraint for NoMintAndBurnSameToken {
    fn name(&self) -> &'static str {
        "NoMintAndBurnSameToken"
    }

    fn check(&self, intents: &[GoalSpec]) -> Result<(), ConstraintError> {
        let mut minted: BTreeSet<String> = BTreeSet::new();
        let mut burned: BTreeSet<String> = BTreeSet::new();
        for g in intents {
            let token = target_key(&g.args).unwrap_or_default();
            match g.verb {
                VerbId::LedgerTokenMint => {
                    minted.insert(token);
                }
                VerbId::LedgerTokenBurn => {
                    burned.insert(token);
                }
                _ => {}
            }
        }
        if let Some(collide) = minted.intersection(&burned).next() {
            return Err(ConstraintError::MintBurnCollision {
                token: collide.clone(),
            });
        }
        Ok(())
    }
}

/// Bound how many irreversible writes a single plan may carry.
pub struct MaxIrreversibleWrites(pub usize);

impl Constraint for MaxIrreversibleWrites {
    fn name(&self) -> &'static str {
        "MaxIrreversibleWrites"
    }

    fn check(&self, intents: &[GoalSpec]) -> Result<(), ConstraintError> {
        let found = intents
            .iter()
            .filter(|g| {
                v1_spec(g.verb)
                    .map(|s| matches!(s.class, VerbClass::WriteIrreversible))
                    .unwrap_or(false)
            })
            .count();
        if found > self.0 {
            return Err(ConstraintError::TooManyIrreversibleWrites {
                limit: self.0,
                found,
            });
        }
        Ok(())
    }
}

fn target_key(args: &BTreeMap<String, serde_json::Value>) -> Option<String> {
    for name in ["target", "token", "feature", "peer", "resource"] {
        if let Some(v) = args.get(name) {
            if let Some(s) = v.as_str() {
                return Some(s.into());
            }
            return Some(v.to_string());
        }
    }
    None
}

// ============================================================================
// DAG caps
// ============================================================================

#[derive(Debug, Clone, PartialEq)]
pub struct IntentDag {
    /// Node indices are positions in the splitter's intent list (0..intent_count).
    pub nodes: Vec<usize>,
    /// Directed edges (parent → child): parent's output feeds child.
    pub edges: Vec<(usize, usize)>,
}

#[derive(Debug, Clone)]
pub struct DagCaps {
    pub max_nodes: usize,
    pub max_edges: usize,
    pub max_depth: usize,
}

impl Default for DagCaps {
    fn default() -> Self {
        Self {
            max_nodes: 16,
            max_edges: 32,
            max_depth: 4,
        }
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Clone)]
pub enum DagError {
    #[error("DAG node count {found} exceeds cap {limit}")]
    NodeCap { limit: usize, found: usize },
    #[error("DAG edge count {found} exceeds cap {limit}")]
    EdgeCap { limit: usize, found: usize },
    #[error("DAG depth {found} exceeds cap {limit}")]
    DepthCap { limit: usize, found: usize },
    #[error("DAG contains a cycle involving node {node}")]
    CycleDetected { node: usize },
    #[error("DAG references unknown intent index {index} (intent_count={intent_count})")]
    UnknownNode { index: usize, intent_count: usize },
    #[error("self-edge forbidden on node {node}")]
    SelfEdge { node: usize },
    #[error("duplicate edge {parent}->{child}")]
    DuplicateEdge { parent: usize, child: usize },
}

/// Validate structure + caps for a dependency DAG.
pub fn validate_dag(dag: &IntentDag, intent_count: usize, caps: &DagCaps) -> Result<(), DagError> {
    if dag.nodes.len() > caps.max_nodes {
        return Err(DagError::NodeCap {
            limit: caps.max_nodes,
            found: dag.nodes.len(),
        });
    }
    if dag.edges.len() > caps.max_edges {
        return Err(DagError::EdgeCap {
            limit: caps.max_edges,
            found: dag.edges.len(),
        });
    }

    let known: BTreeSet<usize> = dag.nodes.iter().copied().collect();
    for n in &dag.nodes {
        if *n >= intent_count {
            return Err(DagError::UnknownNode {
                index: *n,
                intent_count,
            });
        }
    }

    let mut edge_set: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut adjacency: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (p, c) in &dag.edges {
        if p == c {
            return Err(DagError::SelfEdge { node: *p });
        }
        if !known.contains(p) {
            return Err(DagError::UnknownNode {
                index: *p,
                intent_count,
            });
        }
        if !known.contains(c) {
            return Err(DagError::UnknownNode {
                index: *c,
                intent_count,
            });
        }
        if !edge_set.insert((*p, *c)) {
            return Err(DagError::DuplicateEdge {
                parent: *p,
                child: *c,
            });
        }
        adjacency.entry(*p).or_default().push(*c);
    }

    detect_cycle(&dag.nodes, &adjacency)?;
    let depth = longest_path_depth(&dag.nodes, &adjacency);
    if depth > caps.max_depth {
        return Err(DagError::DepthCap {
            limit: caps.max_depth,
            found: depth,
        });
    }
    Ok(())
}

fn detect_cycle(nodes: &[usize], adjacency: &BTreeMap<usize, Vec<usize>>) -> Result<(), DagError> {
    #[derive(Clone, Copy, PartialEq)]
    enum Color {
        White,
        Gray,
        Black,
    }
    let mut color: BTreeMap<usize, Color> = nodes.iter().map(|n| (*n, Color::White)).collect();
    for start in nodes {
        if color[start] != Color::White {
            continue;
        }
        let mut stack: Vec<(usize, usize)> = vec![(*start, 0)];
        color.insert(*start, Color::Gray);
        while let Some((node, idx)) = stack.pop() {
            let children = adjacency.get(&node).cloned().unwrap_or_default();
            if idx < children.len() {
                stack.push((node, idx + 1));
                let child = children[idx];
                match color.get(&child).copied().unwrap_or(Color::White) {
                    Color::White => {
                        color.insert(child, Color::Gray);
                        stack.push((child, 0));
                    }
                    Color::Gray => {
                        return Err(DagError::CycleDetected { node: child });
                    }
                    Color::Black => {}
                }
            } else {
                color.insert(node, Color::Black);
            }
        }
    }
    Ok(())
}

fn longest_path_depth(nodes: &[usize], adjacency: &BTreeMap<usize, Vec<usize>>) -> usize {
    // BFS from every node, track max distance reached. Caller already proved acyclic.
    let mut best = 0usize;
    for start in nodes {
        let mut queue: VecDeque<(usize, usize)> = VecDeque::new();
        queue.push_back((*start, 0));
        while let Some((n, d)) = queue.pop_front() {
            if d > best {
                best = d;
            }
            for child in adjacency.get(&n).cloned().unwrap_or_default() {
                queue.push_back((child, d + 1));
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goal_spec::GOAL_SPEC_VERSION;
    use crate::verb_catalog::catalog_v1_hash;

    fn spec(verb: VerbId, token: &str) -> GoalSpec {
        let mut args = BTreeMap::new();
        args.insert("token".into(), serde_json::Value::String(token.into()));
        GoalSpec {
            goal_spec_version: GOAL_SPEC_VERSION,
            catalog_hash: hex::encode(catalog_v1_hash()),
            verb,
            scope: "implementation".into(),
            title: "t".into(),
            reason: None,
            args,
            confirm_token: Some("tok".into()),
            nonce: hex::encode([1u8; 16]),
            epoch: 0,
        }
    }

    #[test]
    fn no_double_write_admits_singletons() {
        let plan = [
            spec(VerbId::LedgerTokenMint, "A"),
            spec(VerbId::LedgerTokenMint, "B"),
        ];
        NoDoubleWriteSameTarget.check(&plan).expect("ok");
    }

    #[test]
    fn no_double_write_rejects_same_target_twice() {
        let plan = [
            spec(VerbId::LedgerTokenMint, "A"),
            spec(VerbId::LedgerTokenMint, "A"),
        ];
        let err = NoDoubleWriteSameTarget.check(&plan).unwrap_err();
        assert!(matches!(err, ConstraintError::DoubleWrite { .. }));
    }

    #[test]
    fn mint_burn_collision_detected() {
        let plan = [
            spec(VerbId::LedgerTokenMint, "UCR"),
            spec(VerbId::LedgerTokenBurn, "UCR"),
        ];
        let err = NoMintAndBurnSameToken.check(&plan).unwrap_err();
        assert_eq!(
            err,
            ConstraintError::MintBurnCollision {
                token: "UCR".into()
            }
        );
    }

    #[test]
    fn mint_and_burn_different_tokens_ok() {
        let plan = [
            spec(VerbId::LedgerTokenMint, "A"),
            spec(VerbId::LedgerTokenBurn, "B"),
        ];
        NoMintAndBurnSameToken
            .check(&plan)
            .expect("different tokens are fine");
    }

    #[test]
    fn max_irreversible_writes_enforced() {
        let plan = [
            spec(VerbId::LedgerTokenMint, "A"),
            spec(VerbId::LedgerTokenMint, "B"),
            spec(VerbId::LedgerTokenMint, "C"),
        ];
        let err = MaxIrreversibleWrites(2).check(&plan).unwrap_err();
        assert_eq!(
            err,
            ConstraintError::TooManyIrreversibleWrites { limit: 2, found: 3 }
        );
    }

    #[test]
    fn evaluate_chains_constraints_fail_fast() {
        let plan = [
            spec(VerbId::LedgerTokenMint, "UCR"),
            spec(VerbId::LedgerTokenBurn, "UCR"),
        ];
        let rules: Vec<&dyn Constraint> = vec![&NoMintAndBurnSameToken, &MaxIrreversibleWrites(1)];
        let err = evaluate(&rules, &plan).unwrap_err();
        // First rule (mint/burn) trips before the second has a chance.
        assert!(matches!(err, ConstraintError::MintBurnCollision { .. }));
    }

    #[test]
    fn dag_admits_simple_chain() {
        let dag = IntentDag {
            nodes: vec![0, 1, 2],
            edges: vec![(0, 1), (1, 2)],
        };
        validate_dag(&dag, 3, &DagCaps::default()).expect("ok");
    }

    #[test]
    fn dag_rejects_cycle() {
        let dag = IntentDag {
            nodes: vec![0, 1, 2],
            edges: vec![(0, 1), (1, 2), (2, 0)],
        };
        let err = validate_dag(&dag, 3, &DagCaps::default()).unwrap_err();
        assert!(matches!(err, DagError::CycleDetected { .. }));
    }

    #[test]
    fn dag_rejects_self_edge() {
        let dag = IntentDag {
            nodes: vec![0, 1],
            edges: vec![(0, 0)],
        };
        let err = validate_dag(&dag, 2, &DagCaps::default()).unwrap_err();
        assert_eq!(err, DagError::SelfEdge { node: 0 });
    }

    #[test]
    fn dag_rejects_duplicate_edge() {
        let dag = IntentDag {
            nodes: vec![0, 1],
            edges: vec![(0, 1), (0, 1)],
        };
        let err = validate_dag(&dag, 2, &DagCaps::default()).unwrap_err();
        assert_eq!(
            err,
            DagError::DuplicateEdge {
                parent: 0,
                child: 1
            }
        );
    }

    #[test]
    fn dag_rejects_unknown_node() {
        let dag = IntentDag {
            nodes: vec![0, 1, 5],
            edges: vec![],
        };
        let err = validate_dag(&dag, 3, &DagCaps::default()).unwrap_err();
        assert!(matches!(err, DagError::UnknownNode { .. }));
    }

    #[test]
    fn dag_rejects_overflow_node_cap() {
        let dag = IntentDag {
            nodes: (0..5).collect(),
            edges: vec![],
        };
        let caps = DagCaps {
            max_nodes: 3,
            ..DagCaps::default()
        };
        let err = validate_dag(&dag, 10, &caps).unwrap_err();
        assert_eq!(err, DagError::NodeCap { limit: 3, found: 5 });
    }

    #[test]
    fn dag_rejects_overflow_edge_cap() {
        let dag = IntentDag {
            nodes: vec![0, 1, 2, 3],
            edges: vec![(0, 1), (0, 2), (0, 3)],
        };
        let caps = DagCaps {
            max_edges: 2,
            ..DagCaps::default()
        };
        let err = validate_dag(&dag, 10, &caps).unwrap_err();
        assert_eq!(err, DagError::EdgeCap { limit: 2, found: 3 });
    }

    #[test]
    fn dag_rejects_overflow_depth_cap() {
        let dag = IntentDag {
            nodes: vec![0, 1, 2, 3, 4, 5],
            edges: vec![(0, 1), (1, 2), (2, 3), (3, 4), (4, 5)],
        };
        let caps = DagCaps {
            max_depth: 3,
            ..DagCaps::default()
        };
        let err = validate_dag(&dag, 10, &caps).unwrap_err();
        assert!(matches!(err, DagError::DepthCap { .. }));
    }
}
