//! Semantic composition engine backed by petgraph (COMP-2, COMP-4, COMP-5).
//!
//! `Composer` maintains a directed graph where nodes are `CapabilityId` / `FragmentId`
//! entries and edges carry `DependencyEdge` metadata.  It supports:
//! - Fragment registration
//! - Dependency wiring
//! - DFS decomposition of a capability into constituent fragments
//! - Contract-validated composition of fragments into a new capability
//! - Authority-amplification guard: composed scope ⊆ union of constituent scopes
//! - Invalidation propagation: marks upward composites dirty after a fragment changes

use std::collections::{HashMap, HashSet};

// The crate is renamed `pg` in Cargo.toml to avoid "several candidates" ambiguity
// that occurs when petgraph is a direct dep of urace-exchange AND also a direct dep
// of urace-p2p / urace-work (both of which are dependencies of urace-exchange).
// Under Rust 2021 this creates 4 paths to `petgraph` in the import namespace.
type CompGraph<N, E> = pg::Graph<N, E, pg::Directed>;
type GraphNodeIndex = pg::graph::NodeIndex;

use std::collections::BTreeSet;

use thiserror::Error;
use urace_types::EconomyScope;

use crate::bridge::{BridgeError, BridgeId, BridgeRegistry};
use crate::capability_model::{CapabilityId, DependencyEdge, Fragment, FragmentId};

// ── Error ─────────────────────────────────────────────────────────────────────

#[derive(Debug, Error)]
pub enum CompositionError {
    #[error("fragment not found: {0}")]
    FragmentNotFound(String),
    #[error("capability not found: {0}")]
    CapabilityNotFound(String),
    #[error("unsatisfied contracts: {0:?}")]
    UnsatisfiedContracts(Vec<String>),
    #[error("authority amplification detected: composite scope {composite_scope:?} \u{2284} constituent union {constituent_union:?}")]
    AuthorityAmplification {
        composite_scope: Vec<String>,
        constituent_union: Vec<String>,
    },
    #[error("cycle detected in composition graph")]
    CycleDetected,
    /// Rule A — bridge resolution failed (unknown id / endpoint / amplification).
    #[error("bridge resolution failed: {0}")]
    BridgeResolution(#[from] BridgeError),
}

// ── Node kind stored in the petgraph ─────────────────────────────────────────

#[derive(Debug, Clone)]
pub(crate) enum NodeKind {
    Fragment(FragmentId),
    Composite(CapabilityId),
}

// ── Composer ──────────────────────────────────────────────────────────────────

/// Central composition engine.
///
/// Graph topology: Fragment nodes are leaves; Composite (CapabilityId) nodes
/// are interior nodes that point to their constituent Fragment nodes via directed
/// edges carrying `DependencyEdge` metadata.
pub struct Composer {
    /// Petgraph backing store (pub(crate) because NodeKind is crate-internal).
    pub(crate) graph: CompGraph<NodeKind, DependencyEdge>,
    /// Reverse lookup: FragmentId → NodeIndex.
    fragment_index: HashMap<FragmentId, GraphNodeIndex>,
    /// Reverse lookup: CapabilityId → NodeIndex.
    capability_index: HashMap<CapabilityId, GraphNodeIndex>,
    /// Fragment data store.
    fragments: HashMap<FragmentId, Fragment>,
    /// Composite authority ref store.
    composite_authority: HashMap<CapabilityId, String>,
    /// Constituent fragment lists per composite.
    composite_fragments: HashMap<CapabilityId, Vec<FragmentId>>,
    /// Composition scope taint: `max()` of constituent fragment scopes.
    /// One `Required` fragment taints the whole composition to `Required`.
    composite_scope: HashMap<CapabilityId, EconomyScope>,
    /// B3 — per-fragment scope provenance for each composite.
    /// Lets auditors answer "which fragment forced this composite to Required".
    /// Order mirrors the `fragments` slice passed to `compose()`.
    composite_provenance: HashMap<CapabilityId, Vec<(FragmentId, EconomyScope)>>,
    /// Rule A — bridge ids attached to each composite. Union of their
    /// `authority_intersection` extends the constituent authority union when
    /// `check_authority_amplification` runs.
    composite_bridges: HashMap<CapabilityId, Vec<BridgeId>>,
    /// Rule A — frozen union of `authority_intersection` across every bridge
    /// attached to a composite, captured at compose time so later checks do
    /// not need to re-resolve the registry.
    composite_bridge_union: HashMap<CapabilityId, BTreeSet<String>>,
}

impl Composer {
    pub fn new() -> Self {
        Self {
            graph: CompGraph::new(),
            fragment_index: HashMap::new(),
            capability_index: HashMap::new(),
            fragments: HashMap::new(),
            composite_authority: HashMap::new(),
            composite_fragments: HashMap::new(),
            composite_scope: HashMap::new(),
            composite_provenance: HashMap::new(),
            composite_bridges: HashMap::new(),
            composite_bridge_union: HashMap::new(),
        }
    }

    // ── COMP-2: Fragment registration ──────────────────────────────────────

    /// Register a fragment, adding it as a leaf node in the graph.
    pub fn add_fragment(&mut self, fragment: Fragment) -> FragmentId {
        let id = fragment.id.clone();
        if !self.fragment_index.contains_key(&id) {
            let idx = self.graph.add_node(NodeKind::Fragment(id.clone()));
            self.fragment_index.insert(id.clone(), idx);
        }
        self.fragments.insert(id.clone(), fragment);
        id
    }

    // ── COMP-2: Dependency wiring ──────────────────────────────────────────

    /// Add a directed dependency edge from `from` to `to`.
    ///
    /// Both fragments must have been registered already.
    pub fn add_dependency(
        &mut self,
        from: &FragmentId,
        to: &FragmentId,
        edge: DependencyEdge,
    ) -> Result<(), CompositionError> {
        let from_idx = self
            .fragment_index
            .get(from)
            .copied()
            .ok_or_else(|| CompositionError::FragmentNotFound(from.0.clone()))?;
        let to_idx = self
            .fragment_index
            .get(to)
            .copied()
            .ok_or_else(|| CompositionError::FragmentNotFound(to.0.clone()))?;
        self.graph.add_edge(from_idx, to_idx, edge);
        Ok(())
    }

    // ── COMP-2: Decompose ─────────────────────────────────────────────────

    /// DFS from the composite capability node; returns all reachable FragmentIds.
    pub fn decompose(&self, cap_id: &CapabilityId) -> Vec<FragmentId> {
        // If registered as a composite, return its stored fragment list (DFS order).
        if let Some(frags) = self.composite_fragments.get(cap_id) {
            return frags.clone();
        }
        // Otherwise walk the graph from the capability node if it exists.
        let Some(&start) = self.capability_index.get(cap_id) else {
            return vec![];
        };
        let mut dfs = pg::visit::DfsPostOrder::new(&self.graph, start);
        let mut result = vec![];
        while let Some(nx) = dfs.next(&self.graph) {
            if let NodeKind::Fragment(fid) = &self.graph[nx] {
                result.push(fid.clone());
            }
        }
        result
    }

    // ── COMP-2: Compose ───────────────────────────────────────────────────

    /// Compose a set of fragments into a new capability.
    ///
    /// Validates that every `required_contracts` on outgoing dependency edges from
    /// each fragment are satisfied by the contracts present on that fragment's
    /// `SemanticDescriptor`.
    ///
    /// Returns `(CapabilityId, CompositionAttestationRecord)` on success.
    pub fn compose(
        &mut self,
        fragments: &[FragmentId],
        authority_ref: &str,
        timestamp_ms: u64,
    ) -> Result<(CapabilityId, CompositionAttestationRecord), CompositionError> {
        self.compose_with_bridges(
            fragments,
            &[],
            &BridgeRegistry::new(),
            authority_ref,
            timestamp_ms,
        )
    }

    /// Rule A — compose with bridge-extended authority upper bound.
    ///
    /// Equivalent to `compose` except that every `BridgeId` in `bridge_ids`
    /// is resolved against `registry` and its validated
    /// `authority_intersection` is folded into the authority upper bound.
    /// Unknown ids fail-closed via `CompositionError::BridgeResolution`.
    pub fn compose_with_bridges(
        &mut self,
        fragments: &[FragmentId],
        bridge_ids: &[BridgeId],
        registry: &BridgeRegistry,
        authority_ref: &str,
        timestamp_ms: u64,
    ) -> Result<(CapabilityId, CompositionAttestationRecord), CompositionError> {
        // Validate all fragment IDs exist.
        for fid in fragments {
            if !self.fragments.contains_key(fid) {
                return Err(CompositionError::FragmentNotFound(fid.0.clone()));
            }
        }

        // Rule A — resolve bridges before mutating graph state; a missing or
        // amplifying bridge fails the compose before any node is added.
        let bridge_union = registry.union(bridge_ids)?;

        // Validate that every dependency edge's required_contracts are satisfied.
        for fid in fragments {
            let Some(&fidx) = self.fragment_index.get(fid) else {
                continue;
            };
            let frag = &self.fragments[fid];
            for edge_ref in self.graph.edges(fidx) {
                let edge = edge_ref.weight();
                for required in &edge.required_contracts {
                    if !frag.descriptor.contracts.contains(required) {
                        return Err(CompositionError::UnsatisfiedContracts(vec![
                            required.clone()
                        ]));
                    }
                }
            }
        }

        // Build the new capability id.
        let cap_id = CapabilityId::new(uuid::Uuid::now_v7().to_string());

        // Add capability node to graph.
        let cap_idx = self.graph.add_node(NodeKind::Composite(cap_id.clone()));
        self.capability_index.insert(cap_id.clone(), cap_idx);

        // Wire edges from composite to each constituent fragment.
        for fid in fragments {
            let frag_idx = self.fragment_index[fid];
            self.graph.add_edge(
                cap_idx,
                frag_idx,
                DependencyEdge {
                    required_contracts: vec![],
                    min_assurance: 0,
                },
            );
        }

        // Check for cycles introduced by this composition.
        if pg::algo::is_cyclic_directed(&self.graph) {
            // Undo: remove the node (petgraph removes incident edges automatically).
            self.graph.remove_node(cap_idx);
            self.capability_index.remove(&cap_id);
            return Err(CompositionError::CycleDetected);
        }

        self.composite_authority
            .insert(cap_id.clone(), authority_ref.to_owned());
        self.composite_fragments
            .insert(cap_id.clone(), fragments.to_vec());

        // A4 — scope taint: composite scope = max() of constituent fragment scopes.
        // One Required fragment taints the whole composition.
        // B3 — record per-fragment scope provenance so auditors can identify
        // which fragment(s) forced the composite to its final scope.
        let scope_provenance: Vec<(FragmentId, EconomyScope)> = fragments
            .iter()
            .filter_map(|fid| {
                self.fragments
                    .get(fid)
                    .map(|f| (fid.clone(), f.economy_scope))
            })
            .collect();
        let scope_taint = scope_provenance
            .iter()
            .map(|(_, s)| *s)
            .fold(EconomyScope::MetaOnly, EconomyScope::max);
        self.composite_scope.insert(cap_id.clone(), scope_taint);
        self.composite_provenance
            .insert(cap_id.clone(), scope_provenance.clone());
        // Rule A — pin the resolved bridge set to this composite so later
        // audit runs can repeat the amplification check without the registry.
        self.composite_bridges
            .insert(cap_id.clone(), bridge_ids.to_vec());
        self.composite_bridge_union
            .insert(cap_id.clone(), bridge_union);

        // COMP-2 — enforce composition authority invariant inline.
        if let Err(e) = self.check_authority_amplification(&cap_id) {
            self.graph.remove_node(cap_idx);
            self.capability_index.remove(&cap_id);
            self.composite_authority.remove(&cap_id);
            self.composite_fragments.remove(&cap_id);
            self.composite_scope.remove(&cap_id);
            self.composite_bridges.remove(&cap_id);
            self.composite_bridge_union.remove(&cap_id);
            self.composite_provenance.remove(&cap_id);
            return Err(e);
        }

        let attestation = CompositionAttestationRecord {
            composite_id: cap_id.clone(),
            constituent_fragments: fragments.to_vec(),
            timestamp_ms,
            authority_ref: authority_ref.to_owned(),
            economy_scope: scope_taint,
            scope_provenance,
        };

        Ok((cap_id, attestation))
    }

    // ── A4: Composition scope-taint accessor ───────────────────────────────

    /// Return the dual-rail scope taint of a composite capability.
    ///
    /// Equals `max()` of constituent fragment scopes. One `Required` fragment
    /// taints the whole composition to `Required`. Returns `None` for unknown
    /// capability ids.
    pub fn composite_scope(&self, composite: &CapabilityId) -> Option<EconomyScope> {
        self.composite_scope.get(composite).copied()
    }

    // ── B3: Scope provenance accessor ─────────────────────────────────────

    /// Return the per-fragment scope-provenance list recorded at compose time.
    ///
    /// The list has one entry per constituent fragment, in the order supplied
    /// to `compose()`. Auditors use it to identify which fragment(s) forced
    /// the composite scope: when the composite is `Required`, every fragment
    /// in the list with `EconomyScope::Required` is a "forcer". Returns `None`
    /// for unknown composite ids.
    pub fn composite_provenance(
        &self,
        composite: &CapabilityId,
    ) -> Option<&Vec<(FragmentId, EconomyScope)>> {
        self.composite_provenance.get(composite)
    }

    // ── Rule A: Bridge-set accessor ───────────────────────────────────────

    /// Return the bridge ids attached to a composite at compose time.
    /// Returns `None` for unknown composite ids; an empty slice means the
    /// composite was built without bridges.
    pub fn composite_bridges(&self, composite: &CapabilityId) -> Option<&Vec<BridgeId>> {
        self.composite_bridges.get(composite)
    }

    /// Return the frozen union of bridge `authority_intersection` scopes
    /// attached to a composite. Returns `None` for unknown composite ids.
    pub fn composite_bridge_union(
        &self,
        composite: &CapabilityId,
    ) -> Option<&BTreeSet<String>> {
        self.composite_bridge_union.get(composite)
    }

    // ── COMP-2: Authority amplification guard ─────────────────────────────

    // Also called inline by compose(); remains pub for callers validating existing composites.
    /// Reject the composition if the composite's authority scope exceeds the
    /// union of constituent fragment scopes.
    ///
    /// "Scope" is modelled as the contracts list from each fragment's
    /// SemanticDescriptor.  A composite may not introduce contracts not present
    /// in any of its constituents.
    pub fn check_authority_amplification(
        &self,
        composite: &CapabilityId,
    ) -> Result<(), CompositionError> {
        let Some(frags) = self.composite_fragments.get(composite) else {
            return Err(CompositionError::CapabilityNotFound(composite.0.clone()));
        };

        let mut constituent_union: HashSet<String> = HashSet::new();
        for fid in frags {
            if let Some(f) = self.fragments.get(fid) {
                for c in &f.descriptor.contracts {
                    constituent_union.insert(c.clone());
                }
            }
        }

        // Rule A — extend the upper bound with each attached bridge's
        // `authority_intersection`. Bridges are validated at construction, so
        // every tag in this set is already bounded by `src ∩ dst`.
        if let Some(bridge_union) = self.composite_bridge_union.get(composite) {
            for tag in bridge_union {
                constituent_union.insert(tag.clone());
            }
        }

        // The composite's authority ref scope: derive it from the authority_ref
        // string — by convention it encodes scope tags as comma-separated values
        // after a colon, e.g. "auth-1:read,write".  Empty scope = no amplification
        // concern at this level.
        let composite_scope = scope_from_authority_ref(
            self.composite_authority
                .get(composite)
                .map(String::as_str)
                .unwrap_or(""),
        );

        if composite_scope.is_empty() {
            return Ok(());
        }

        // Every scope tag in composite_scope must appear in constituent_union.
        let violations: Vec<String> = composite_scope
            .iter()
            .filter(|s| !constituent_union.contains(s.as_str()))
            .cloned()
            .collect();

        if violations.is_empty() {
            return Ok(());
        }

        let mut cu_sorted: Vec<String> = constituent_union.into_iter().collect();
        cu_sorted.sort();
        let mut cs_sorted = composite_scope.clone();
        cs_sorted.sort();

        Err(CompositionError::AuthorityAmplification {
            composite_scope: cs_sorted,
            constituent_union: cu_sorted,
        })
    }

    // ── Gap detection helper ───────────────────────────────────────────────

    /// Iterate all directed `(source_fragment, target_fragment, edge)` triples
    /// where both endpoints are `Fragment` nodes.
    ///
    /// Used by `GapDetector` to find dependency edges whose target fragment is
    /// absent from the `FragmentRegistry`.
    pub fn fragment_dependency_edges(&self) -> Vec<(FragmentId, FragmentId, &DependencyEdge)> {
        let mut result = vec![];
        for edge_idx in self.graph.edge_indices() {
            let (src_nx, dst_nx) = self.graph.edge_endpoints(edge_idx).unwrap();
            let src = &self.graph[src_nx];
            let dst = &self.graph[dst_nx];
            if let (NodeKind::Fragment(s), NodeKind::Fragment(d)) = (src, dst) {
                result.push((s.clone(), d.clone(), &self.graph[edge_idx]));
            }
        }
        result
    }

    // ── COMP-4: Invalidation propagation ─────────────────────────────────

    /// Walk the graph upward from `changed` and collect all composite
    /// CapabilityIds that (transitively) depend on it.
    pub fn invalidate(&mut self, changed: &FragmentId) -> Vec<CapabilityId> {
        let Some(&changed_idx) = self.fragment_index.get(changed) else {
            return vec![];
        };

        // Build a reverse edge map once: dst → [src].
        let reverse: HashMap<GraphNodeIndex, Vec<GraphNodeIndex>> = {
            let mut rev: HashMap<GraphNodeIndex, Vec<GraphNodeIndex>> = HashMap::new();
            for edge in self.graph.edge_indices() {
                let (src, dst) = self.graph.edge_endpoints(edge).unwrap();
                rev.entry(dst).or_default().push(src);
            }
            rev
        };

        let mut affected = vec![];
        let mut visited: HashSet<GraphNodeIndex> = HashSet::new();
        let mut stack = vec![changed_idx];

        while let Some(nx) = stack.pop() {
            if !visited.insert(nx) {
                continue;
            }
            if let NodeKind::Composite(cap_id) = &self.graph[nx] {
                affected.push(cap_id.clone());
            }
            if let Some(parents) = reverse.get(&nx) {
                for &p in parents {
                    if !visited.contains(&p) {
                        stack.push(p);
                    }
                }
            }
        }

        affected
    }
}

impl Default for Composer {
    fn default() -> Self {
        Self::new()
    }
}

// ── COMP-5: Provenance record ─────────────────────────────────────────────────

/// Provenance attestation produced when `compose()` succeeds.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CompositionAttestationRecord {
    pub composite_id: CapabilityId,
    pub constituent_fragments: Vec<FragmentId>,
    pub timestamp_ms: u64,
    pub authority_ref: String,
    /// Dual-rail scope taint: `max()` of constituent fragment scopes.
    #[serde(default)]
    pub economy_scope: EconomyScope,
    /// B3 — per-fragment scope provenance in the order fragments were composed.
    /// Auditors use this to identify which fragment(s) forced the composite scope.
    #[serde(default)]
    pub scope_provenance: Vec<(FragmentId, EconomyScope)>,
}

// ── Helpers ───────────────────────────────────────────────────────────────────

/// Parse scope tags from an authority_ref string.
/// Convention: "auth-name:tag1,tag2,tag3"  (empty → no tags).
fn scope_from_authority_ref(authority_ref: &str) -> Vec<String> {
    if let Some(pos) = authority_ref.find(':') {
        let tags_str = &authority_ref[pos + 1..];
        if tags_str.is_empty() {
            return vec![];
        }
        return tags_str.split(',').map(|s| s.trim().to_owned()).collect();
    }
    vec![]
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability_model::{Fragment, FragmentId, SemanticDescriptor};

    fn make_fragment(id: &str, contracts: &[&str]) -> Fragment {
        Fragment {
            id: FragmentId::new(id),
            descriptor: SemanticDescriptor {
                name: id.to_owned(),
                version: "1.0.0".to_owned(),
                coordinates: vec![],
                contracts: contracts.iter().map(|s| s.to_string()).collect(),
            },
            content_hash: [0u8; 32],
            evidence: vec![],
            economy_scope: urace_types::EconomyScope::default(),
        }
    }

    fn make_fragment_scoped(
        id: &str,
        contracts: &[&str],
        scope: urace_types::EconomyScope,
    ) -> Fragment {
        let mut f = make_fragment(id, contracts);
        f.economy_scope = scope;
        f
    }

    #[test]
    fn test_add_fragment_and_decompose_via_compose() {
        let mut c = Composer::new();
        let fa = make_fragment("f-a", &["read"]);
        let fb = make_fragment("f-b", &["write"]);
        let fa_id = c.add_fragment(fa);
        let fb_id = c.add_fragment(fb);

        let (cap_id, attestation) = c
            .compose(&[fa_id.clone(), fb_id.clone()], "auth-1", 1000)
            .unwrap();

        assert_eq!(attestation.composite_id, cap_id);
        assert_eq!(attestation.constituent_fragments.len(), 2);
        assert_eq!(attestation.authority_ref, "auth-1");

        let decomposed = c.decompose(&cap_id);
        assert!(decomposed.contains(&fa_id));
        assert!(decomposed.contains(&fb_id));
    }

    #[test]
    fn test_multi_node_composition() {
        let mut c = Composer::new();
        let ids: Vec<FragmentId> = (0..5)
            .map(|i| c.add_fragment(make_fragment(&format!("frag-{i}"), &["scope-x"])))
            .collect();

        let (cap_id, rec) = c.compose(&ids, "auth-multi", 2000).unwrap();
        assert_eq!(rec.constituent_fragments.len(), 5);
        let decomposed = c.decompose(&cap_id);
        assert_eq!(decomposed.len(), 5);
    }

    #[test]
    fn test_compose_unknown_fragment_errors() {
        let mut c = Composer::new();
        let ghost = FragmentId::new("ghost");
        let err = c.compose(&[ghost], "auth-1", 0).unwrap_err();
        assert!(matches!(err, CompositionError::FragmentNotFound(_)));
    }

    #[test]
    fn test_cycle_detection_via_dependency() {
        let mut c = Composer::new();
        let fa = make_fragment("fa", &[]);
        let fb = make_fragment("fb", &[]);
        let fa_id = c.add_fragment(fa);
        let fb_id = c.add_fragment(fb);
        c.add_dependency(
            &fa_id,
            &fb_id,
            DependencyEdge {
                required_contracts: vec![],
                min_assurance: 0,
            },
        )
        .unwrap();
        c.add_dependency(
            &fb_id,
            &fa_id,
            DependencyEdge {
                required_contracts: vec![],
                min_assurance: 0,
            },
        )
        .unwrap();
        // Cycle now exists; compose should detect it.
        let err = c.compose(&[fa_id, fb_id], "auth", 0).unwrap_err();
        assert!(matches!(err, CompositionError::CycleDetected));
    }

    #[test]
    fn test_authority_amplification_rejection() {
        let mut c = Composer::new();
        // Fragment only has scope "read".
        let fa = make_fragment("fa-amp", &["read"]);
        let fa_id = c.add_fragment(fa);

        // Composite authority_ref claims "read,write,admin" — write and admin are absent.
        // compose() now enforces the guard inline; it must return Err directly.
        let err = c.compose(&[fa_id], "auth:read,write,admin", 0).unwrap_err();
        assert!(matches!(
            err,
            CompositionError::AuthorityAmplification { .. }
        ));
    }

    #[test]
    fn test_authority_amplification_accepted() {
        let mut c = Composer::new();
        let fa = make_fragment("fa-ok", &["read", "write"]);
        let fa_id = c.add_fragment(fa);

        let (cap_id, _) = c.compose(&[fa_id], "auth:read,write", 0).unwrap();
        assert!(c.check_authority_amplification(&cap_id).is_ok());
    }

    #[test]
    fn test_invalidate_propagates_to_composites() {
        let mut c = Composer::new();
        let fa = make_fragment("fa-inv", &[]);
        let fb = make_fragment("fb-inv", &[]);
        let fa_id = c.add_fragment(fa);
        let fb_id = c.add_fragment(fb);

        let (cap_id, _) = c
            .compose(&[fa_id.clone(), fb_id.clone()], "auth", 0)
            .unwrap();

        let affected = c.invalidate(&fa_id);
        assert!(
            affected.contains(&cap_id),
            "composite must be in affected list"
        );
    }

    #[test]
    fn test_invalidate_unknown_fragment_returns_empty() {
        let mut c = Composer::new();
        let ghost = FragmentId::new("ghost-inv");
        let affected = c.invalidate(&ghost);
        assert!(affected.is_empty());
    }

    #[test]
    fn test_attestation_record_fields() {
        let mut c = Composer::new();
        let f = make_fragment("f-att", &[]);
        let fid = c.add_fragment(f);
        let (_, rec) = c.compose(&[fid.clone()], "auth-provenance", 9999).unwrap();
        assert_eq!(rec.timestamp_ms, 9999);
        assert_eq!(rec.authority_ref, "auth-provenance");
        assert_eq!(rec.constituent_fragments, vec![fid]);
    }

    #[test]
    fn a4_all_meta_only_composes_to_meta_only() {
        let mut c = Composer::new();
        let fa = make_fragment_scoped("fa-mo", &[], EconomyScope::MetaOnly);
        let fb = make_fragment_scoped("fb-mo", &[], EconomyScope::MetaOnly);
        let fa_id = c.add_fragment(fa);
        let fb_id = c.add_fragment(fb);
        let (cap_id, rec) = c.compose(&[fa_id, fb_id], "auth", 0).unwrap();
        assert_eq!(rec.economy_scope, EconomyScope::MetaOnly);
        assert_eq!(c.composite_scope(&cap_id), Some(EconomyScope::MetaOnly));
    }

    #[test]
    fn a4_all_required_composes_to_required() {
        let mut c = Composer::new();
        let fa = make_fragment_scoped("fa-r", &[], EconomyScope::Required);
        let fb = make_fragment_scoped("fb-r", &[], EconomyScope::Required);
        let fa_id = c.add_fragment(fa);
        let fb_id = c.add_fragment(fb);
        let (cap_id, rec) = c.compose(&[fa_id, fb_id], "auth", 0).unwrap();
        assert_eq!(rec.economy_scope, EconomyScope::Required);
        assert_eq!(c.composite_scope(&cap_id), Some(EconomyScope::Required));
    }

    #[test]
    fn a4_mixed_scope_taints_to_required() {
        let mut c = Composer::new();
        let fa = make_fragment_scoped("fa-mix", &[], EconomyScope::MetaOnly);
        let fb = make_fragment_scoped("fb-mix", &[], EconomyScope::Required);
        let fa_id = c.add_fragment(fa);
        let fb_id = c.add_fragment(fb);
        let (cap_id, rec) = c.compose(&[fa_id, fb_id], "auth", 0).unwrap();
        assert_eq!(rec.economy_scope, EconomyScope::Required);
        assert_eq!(c.composite_scope(&cap_id), Some(EconomyScope::Required));
    }

    #[test]
    fn a4_composite_scope_none_for_unknown_capability() {
        let c = Composer::new();
        let ghost = CapabilityId::new("ghost-cap");
        assert_eq!(c.composite_scope(&ghost), None);
    }

    // ── B3: Scope provenance tests ───────────────────────────────────────
    #[test]
    fn b3_provenance_records_each_fragment_scope() {
        let mut c = Composer::new();
        let fa = make_fragment_scoped("fa-prov", &[], EconomyScope::MetaOnly);
        let fb = make_fragment_scoped("fb-prov", &[], EconomyScope::MetaOnly);
        let fa_id = c.add_fragment(fa);
        let fb_id = c.add_fragment(fb);
        let (cap_id, rec) = c
            .compose(&[fa_id.clone(), fb_id.clone()], "auth", 0)
            .unwrap();
        // One provenance entry per constituent, in input order.
        assert_eq!(rec.scope_provenance.len(), 2);
        assert_eq!(
            rec.scope_provenance[0],
            (fa_id.clone(), EconomyScope::MetaOnly)
        );
        assert_eq!(
            rec.scope_provenance[1],
            (fb_id.clone(), EconomyScope::MetaOnly)
        );
        // Composer getter mirrors the attestation.
        let stored = c.composite_provenance(&cap_id).unwrap();
        assert_eq!(stored, &rec.scope_provenance);
    }

    #[test]
    fn b3_provenance_identifies_required_forcer() {
        let mut c = Composer::new();
        let fa = make_fragment_scoped("fa-forcer", &[], EconomyScope::MetaOnly);
        let fb = make_fragment_scoped("fb-forcer", &[], EconomyScope::Required);
        let fc = make_fragment_scoped("fc-forcer", &[], EconomyScope::MetaOnly);
        let fa_id = c.add_fragment(fa);
        let fb_id = c.add_fragment(fb);
        let fc_id = c.add_fragment(fc);
        let (_, rec) = c
            .compose(&[fa_id.clone(), fb_id.clone(), fc_id.clone()], "auth", 0)
            .unwrap();
        assert_eq!(rec.economy_scope, EconomyScope::Required);
        // Exactly one entry forced Required.
        let forcers: Vec<&FragmentId> = rec
            .scope_provenance
            .iter()
            .filter(|(_, s)| *s == EconomyScope::Required)
            .map(|(fid, _)| fid)
            .collect();
        assert_eq!(forcers, vec![&fb_id]);
    }

    #[test]
    fn b3_provenance_absent_for_unknown_composite() {
        let c = Composer::new();
        let ghost = CapabilityId::new("ghost-prov");
        assert!(c.composite_provenance(&ghost).is_none());
    }

    #[test]
    fn compose_rejects_authority_amplification_automatically() {
        let mut c = Composer::new();
        // Both fragments carry only "read" in their contracts.
        let fa = make_fragment("fa-auto-amp", &["read"]);
        let fb = make_fragment("fb-auto-amp", &["read"]);
        let fa_id = c.add_fragment(fa);
        let fb_id = c.add_fragment(fb);

        // authority_ref scope "read,write" is a superset — "write" is absent from both fragments.
        let err = c
            .compose(&[fa_id.clone(), fb_id.clone()], "auth:read,write", 0)
            .unwrap_err();
        assert!(
            matches!(err, CompositionError::AuthorityAmplification { .. }),
            "expected AuthorityAmplification, got {err:?}",
        );

        // The graph must not retain any node for the rejected composite.
        let composite_nodes: Vec<_> = c
            .graph
            .node_indices()
            .filter(|&nx| matches!(&c.graph[nx], NodeKind::Composite(_)))
            .collect();
        assert!(
            composite_nodes.is_empty(),
            "rollback failed: composite node still present in graph",
        );
    }

    // ── Rule A — bridge-aware composition tests ─────────────────────────

    fn btset(xs: &[&str]) -> BTreeSet<String> {
        xs.iter().map(|x| (*x).to_owned()).collect()
    }

    #[test]
    fn compose_with_bridges_extends_authority_union() {
        let mut c = Composer::new();
        // Fragments grant only "read"; authority_ref demands "read,cross" —
        // "cross" is absent from any fragment, so without a bridge the compose
        // must fail. With a bridge whose intersection contains "cross", it
        // becomes the single legal path to "cross" in the composite.
        let fa = make_fragment("fa-bridge-ok", &["read"]);
        let fb = make_fragment("fb-bridge-ok", &["read"]);
        let fa_id = c.add_fragment(fa);
        let fb_id = c.add_fragment(fb);

        let mut reg = BridgeRegistry::new();
        let bridge = crate::bridge::Bridge::new(
            BridgeId::new("b-cross"),
            CapabilityId::new("env-src"),
            CapabilityId::new("env-dst"),
            &btset(&["read", "cross"]),
            &btset(&["read", "cross"]),
            btset(&["cross"]),
        )
        .expect("valid bridge");
        reg.register(bridge).unwrap();

        let (cap_id, _att) = c
            .compose_with_bridges(
                &[fa_id, fb_id],
                &[BridgeId::new("b-cross")],
                &reg,
                "auth:read,cross",
                0,
            )
            .expect("bridge-extended compose must succeed");

        let bu = c.composite_bridge_union(&cap_id).unwrap();
        assert!(bu.contains("cross"));
    }

    #[test]
    fn compose_with_bridges_fails_closed_on_unknown_bridge() {
        let mut c = Composer::new();
        let fa = make_fragment("fa-bridge-miss", &["read"]);
        let fa_id = c.add_fragment(fa);
        let reg = BridgeRegistry::new();
        let err = c
            .compose_with_bridges(
                &[fa_id],
                &[BridgeId::new("b-does-not-exist")],
                &reg,
                "auth:read",
                0,
            )
            .unwrap_err();
        assert!(matches!(err, CompositionError::BridgeResolution(_)));
        // Rollback — no composite retained.
        let composite_nodes: Vec<_> = c
            .graph
            .node_indices()
            .filter(|&nx| matches!(&c.graph[nx], NodeKind::Composite(_)))
            .collect();
        assert!(composite_nodes.is_empty());
    }

    #[test]
    fn bridge_union_bounded_by_construction_invariant() {
        // A bridge cannot even be constructed with a tag outside src ∩ dst,
        // so the composer can trust `bridge_union` without re-validation.
        let err = crate::bridge::Bridge::new(
            BridgeId::new("b-bad"),
            CapabilityId::new("env-src"),
            CapabilityId::new("env-dst"),
            &btset(&["read"]),
            &btset(&["read"]),
            btset(&["escalate"]),
        )
        .unwrap_err();
        assert!(matches!(
            err,
            crate::bridge::BridgeError::AuthorityAmplification { .. }
        ));
    }

    #[test]
    fn compose_default_bridges_empty() {
        let mut c = Composer::new();
        let fa = make_fragment("fa-default", &["read"]);
        let fa_id = c.add_fragment(fa);
        let (cap_id, _) = c.compose(&[fa_id], "auth:read", 0).unwrap();
        let ids = c.composite_bridges(&cap_id).expect("ids present");
        assert!(ids.is_empty());
        let u = c.composite_bridge_union(&cap_id).expect("union present");
        assert!(u.is_empty());
    }
}
