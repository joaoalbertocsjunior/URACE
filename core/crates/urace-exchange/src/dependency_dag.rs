//! DAG resolution for composed feature atoms.
//!
//! Resolves a feature atom's full transitive dependency DAG using BFS and builds
//! depth-weighted publisher shares normalised to 10,000 bps.

use crate::feature_catalog::FeatureCatalog;
use crate::genesis_catalog::GENESIS_PUBLISHER_ID;
use std::collections::{HashMap, VecDeque};

pub const WEIGHT_DEPTH_0: u64 = 70;
pub const WEIGHT_DEPTH_1: u64 = 20;
pub const WEIGHT_DEPTH_2: u64 = 7;
pub const WEIGHT_DEPTH_3_PLUS: u64 = 2;

#[derive(Debug, Clone)]
pub struct DagNode {
    pub atom_id: String,
    pub depth: u32,
    pub publisher_id: String,
}

#[derive(Debug, Clone)]
pub struct DagResolution {
    pub root_atom_id: String,
    pub dep_nodes: Vec<DagNode>,
    /// Normalised (publisher_id, weight_bps) pairs summing to 10_000 bps.
    pub publisher_weights: Vec<(String, u64)>,
    pub total_dep_count: u32,
    pub max_depth: u32,
}

impl DagResolution {
    pub fn all_atom_ids(&self) -> Vec<String> {
        let mut ids = vec![self.root_atom_id.clone()];
        for n in &self.dep_nodes {
            ids.push(n.atom_id.clone());
        }
        ids
    }
}

#[derive(Debug, thiserror::Error)]
pub enum DagError {
    #[error("dependency cycle detected involving atom {0:?}")]
    Cycle(String),
    #[error("atom {0:?} not found in catalog")]
    UnknownAtom(String),
}

fn depth_weight(depth: u32) -> u64 {
    match depth {
        0 => WEIGHT_DEPTH_0,
        1 => WEIGHT_DEPTH_1,
        2 => WEIGHT_DEPTH_2,
        _ => WEIGHT_DEPTH_3_PLUS,
    }
}

/// Resolve the full transitive DAG for `root_atom_id` via BFS.
///
/// Atoms not in catalog are silently skipped (remote atoms).
/// Returns `DagError::Cycle` if the root appears in any dep chain.
/// Returns `DagError::UnknownAtom` if the root is not in the catalog.
pub fn resolve_dag(
    root_atom_id: &str,
    catalog: &FeatureCatalog,
) -> Result<DagResolution, DagError> {
    let root_atom = catalog
        .get(root_atom_id)
        .ok_or_else(|| DagError::UnknownAtom(root_atom_id.to_owned()))?;

    // visited: atom_id → min depth at which it was first visited
    let mut visited: HashMap<String, u32> = HashMap::new();
    let mut dep_nodes: Vec<DagNode> = Vec::new();

    // BFS queue contains (atom_id, depth_of_its_children)
    // Start by enqueuing the root's direct deps at depth 1
    let mut queue: VecDeque<(String, u32)> = VecDeque::new();
    for dep_id in &root_atom.kind.dependencies {
        queue.push_back((dep_id.clone(), 1));
    }

    while let Some((atom_id, depth)) = queue.pop_front() {
        // Cycle detection: if the queued atom_id IS the root, that's a cycle.
        if atom_id == root_atom_id {
            return Err(DagError::Cycle(atom_id));
        }

        // If already visited at a shallower depth, skip.
        if let Some(&prev_depth) = visited.get(&atom_id) {
            if prev_depth <= depth {
                continue;
            }
        }

        // Look up in catalog; skip silently if not found (remote atom).
        let atom = match catalog.get(&atom_id) {
            Some(a) => a,
            None => continue,
        };

        visited.insert(atom_id.clone(), depth);
        dep_nodes.push(DagNode {
            atom_id: atom_id.clone(),
            depth,
            publisher_id: atom.kind.publisher_id.clone(),
        });

        // Enqueue children at depth+1.
        for child_id in &atom.kind.dependencies {
            if child_id == root_atom_id {
                return Err(DagError::Cycle(child_id.clone()));
            }
            queue.push_back((child_id.clone(), depth + 1));
        }
    }

    let max_depth = dep_nodes.iter().map(|n| n.depth).max().unwrap_or(0);
    let total_dep_count = dep_nodes.len() as u32;
    let publisher_weights = compute_publisher_weights(&root_atom.kind.publisher_id, &dep_nodes);

    Ok(DagResolution {
        root_atom_id: root_atom_id.to_owned(),
        dep_nodes,
        publisher_weights,
        total_dep_count,
        max_depth,
    })
}

fn compute_publisher_weights(root_publisher: &str, dep_nodes: &[DagNode]) -> Vec<(String, u64)> {
    let mut raw: HashMap<String, u64> = HashMap::new();

    // Root at depth 0.
    if root_publisher != GENESIS_PUBLISHER_ID {
        *raw.entry(root_publisher.to_owned()).or_insert(0) += depth_weight(0);
    }

    for node in dep_nodes {
        if node.publisher_id == GENESIS_PUBLISHER_ID {
            continue;
        }
        *raw.entry(node.publisher_id.clone()).or_insert(0) += depth_weight(node.depth);
    }

    // If all publishers are genesis, attribute full weight to the root publisher.
    if raw.is_empty() {
        return vec![(root_publisher.to_owned(), 10_000)];
    }

    let total_raw: u64 = raw.values().sum();

    // Normalise to 10_000 bps.
    let mut result: Vec<(String, u64)> = raw
        .iter()
        .map(|(pub_id, &w)| {
            let bps = w * 10_000 / total_raw;
            (pub_id.clone(), bps)
        })
        .collect();

    // Sort descending so the highest-weight entry is first (rounding remainder goes there).
    result.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    // Fix rounding remainder: add to the highest-weight entry.
    let allocated: u64 = result.iter().map(|(_, w)| w).sum();
    if allocated < 10_000 {
        result[0].1 += 10_000 - allocated;
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature_catalog::{AtomDescriptor, FeatureCatalog};

    fn make_desc(capability: &str, publisher_id: &str) -> AtomDescriptor {
        AtomDescriptor {
            capability: capability.to_owned(),
            interface_sha384: "a".repeat(96),
            acceptance_sha384: "b".repeat(96),
            content_sha384: "c".repeat(96),
            dependencies: vec![],
            publisher_id: publisher_id.to_owned(),
            license_id: "MIT".to_owned(),
            category: None,
            borrow_cost_ucr: None,
        }
    }

    fn make_desc_uniq(capability: &str, publisher_id: &str, seed: u8) -> AtomDescriptor {
        AtomDescriptor {
            capability: capability.to_owned(),
            interface_sha384: format!("{:a>95}{:01x}", "", seed & 0xf),
            acceptance_sha384: format!("{:b>95}{:01x}", "", seed & 0xf),
            content_sha384: format!("{:c>95}{:01x}", "", seed & 0xf),
            dependencies: vec![],
            publisher_id: publisher_id.to_owned(),
            license_id: "MIT".to_owned(),
            category: None,
            borrow_cost_ucr: None,
        }
    }

    #[test]
    fn single_atom_no_deps() {
        let cat = FeatureCatalog::new();
        let atom = cat
            .declare_atom("root", make_desc("do root thing", "alice"), None)
            .unwrap();
        let dag = resolve_dag(&atom.id, &cat).unwrap();
        assert!(dag.dep_nodes.is_empty());
        assert_eq!(dag.total_dep_count, 0);
        assert_eq!(dag.publisher_weights.len(), 1);
        assert_eq!(dag.publisher_weights[0], ("alice".to_owned(), 10_000));
    }

    #[test]
    fn root_not_found() {
        let cat = FeatureCatalog::new();
        let result = resolve_dag("nonexistent-atom-id", &cat);
        assert!(matches!(result, Err(DagError::UnknownAtom(_))));
    }

    #[test]
    fn genesis_publisher_excluded_from_weights() {
        // A root with no deps owned by genesis: all weight goes to genesis publisher
        // (all_genesis fallback returns root publisher).
        let cat = FeatureCatalog::new();
        let atom = cat
            .declare_atom(
                "genesis-only",
                make_desc("genesis primitive", GENESIS_PUBLISHER_ID),
                None,
            )
            .unwrap();

        let dag = resolve_dag(&atom.id, &cat).unwrap();
        // publisher_weights has the root publisher (genesis), weight = 10_000
        // (the all-genesis fallback returns the root publisher even though they are genesis)
        assert_eq!(dag.publisher_weights.len(), 1);
        assert_eq!(dag.publisher_weights[0].1, 10_000);
    }

    #[test]
    fn publisher_weights_sum_to_10000_no_deps() {
        // Single-atom case: weight must be 10_000.
        let cat = FeatureCatalog::new();
        let atom = cat
            .declare_atom("solo", make_desc_uniq("solo cap", "alice", 1), None)
            .unwrap();
        let dag = resolve_dag(&atom.id, &cat).unwrap();
        let total: u64 = dag.publisher_weights.iter().map(|(_, w)| w).sum();
        assert_eq!(
            total, 10_000,
            "publisher_weights must sum to exactly 10_000 bps"
        );
    }

    #[test]
    fn all_atom_ids_includes_root() {
        let cat = FeatureCatalog::new();
        let atom = cat
            .declare_atom("root-only", make_desc("just root", "alice"), None)
            .unwrap();
        let dag = resolve_dag(&atom.id, &cat).unwrap();
        let ids = dag.all_atom_ids();
        assert!(ids.contains(&atom.id), "all_atom_ids must include the root");
    }

    #[test]
    fn depth_weight_values() {
        assert_eq!(depth_weight(0), WEIGHT_DEPTH_0);
        assert_eq!(depth_weight(1), WEIGHT_DEPTH_1);
        assert_eq!(depth_weight(2), WEIGHT_DEPTH_2);
        assert_eq!(depth_weight(3), WEIGHT_DEPTH_3_PLUS);
        assert_eq!(depth_weight(100), WEIGHT_DEPTH_3_PLUS);
    }

    #[test]
    fn compute_publisher_weights_normalises_to_10000() {
        // Directly test weight normalisation logic with a mix of publishers.
        let nodes = vec![
            DagNode {
                atom_id: "a1".to_owned(),
                depth: 1,
                publisher_id: "bob".to_owned(),
            },
            DagNode {
                atom_id: "a2".to_owned(),
                depth: 2,
                publisher_id: "carol".to_owned(),
            },
        ];
        let weights = compute_publisher_weights("alice", &nodes);
        let total: u64 = weights.iter().map(|(_, w)| w).sum();
        assert_eq!(total, 10_000);
    }
}
