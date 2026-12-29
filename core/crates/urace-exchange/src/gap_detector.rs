//! Executor gap-bridging: finds unresolved dependency edges and creates bridge requests (COMP-7).
//!
//! A gap exists when a `DependencyEdge` in the `Composer` graph points to a
//! target `FragmentId` that is not registered in the `FragmentRegistry`.
//! Each gap is dispatched to an executor as a `BridgeRequest`.

use uuid::Uuid;

use crate::capability_model::{FragmentId, SemanticDescriptor};
use crate::composition::Composer;
use crate::fragment_registry::FragmentRegistry;

// ── GapReport ─────────────────────────────────────────────────────────────────

/// Describes a missing fragment between two registered fragments.
#[derive(Debug, Clone)]
pub struct GapReport {
    /// Semantic description of the fragment that is absent from the registry.
    pub missing_fragment_descriptor: SemanticDescriptor,
    /// Source fragment that declares the dependency.
    pub source_fragment: FragmentId,
    /// Target fragment ID that was required but is absent.
    pub target_fragment: FragmentId,
}

// ── BridgeRequest ─────────────────────────────────────────────────────────────

/// A request dispatched to an executor to produce the missing bridge fragment.
#[derive(Debug, Clone)]
pub struct BridgeRequest {
    pub gap: GapReport,
    pub executor_ref: String,
    pub authority_ref: String,
    pub task_id: String,
}

// ── GapDetector ───────────────────────────────────────────────────────────────

pub struct GapDetector;

impl GapDetector {
    /// Scan the `Composer` graph for dependency edges whose target fragment is
    /// absent from `registry`.
    ///
    /// An edge `(src_fragment → dst_fragment)` where `dst_fragment` is not in
    /// the registry is a gap.  The required contracts from the edge's
    /// `DependencyEdge` are captured in `GapReport::missing_fragment_descriptor`.
    pub fn scan(composer: &Composer, registry: &FragmentRegistry) -> Vec<GapReport> {
        let mut gaps = vec![];

        for (src_fid, dst_fid, edge) in composer.fragment_dependency_edges() {
            // Gap: destination fragment not in registry.
            if registry.get(&dst_fid).is_none() {
                gaps.push(GapReport {
                    missing_fragment_descriptor: SemanticDescriptor {
                        name: dst_fid.0.clone(),
                        version: "unknown".to_owned(),
                        coordinates: vec![],
                        contracts: edge.required_contracts.clone(),
                    },
                    source_fragment: src_fid,
                    target_fragment: dst_fid,
                });
            }
        }

        gaps
    }

    /// Create a `BridgeRequest` from a gap report.
    pub fn dispatch_bridge_request(gap: &GapReport, executor_ref: &str) -> BridgeRequest {
        BridgeRequest {
            gap: gap.clone(),
            executor_ref: executor_ref.to_owned(),
            authority_ref: String::new(),
            task_id: Uuid::now_v7().to_string(),
        }
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability_model::{DependencyEdge, Fragment, FragmentId, SemanticDescriptor};
    use crate::composition::Composer;
    use crate::fragment_registry::FragmentRegistry;

    fn make_fragment(id: &str) -> Fragment {
        Fragment {
            id: FragmentId::new(id),
            descriptor: SemanticDescriptor {
                name: id.to_owned(),
                version: "1.0.0".to_owned(),
                coordinates: vec![],
                contracts: vec![],
            },
            content_hash: [0u8; 32],
            evidence: vec![],
            economy_scope: urace_types::EconomyScope::default(),
        }
    }

    #[test]
    fn detect_gap_target_absent_from_registry() {
        let mut composer = Composer::new();
        let fa = make_fragment("src-frag");
        let fb = make_fragment("missing-frag"); // in graph but NOT in registry
        let fa_id = composer.add_fragment(fa.clone());
        let fb_id = composer.add_fragment(fb.clone());
        composer
            .add_dependency(
                &fa_id,
                &fb_id,
                DependencyEdge {
                    required_contracts: vec!["needs:TokenStream".to_owned()],
                    min_assurance: 1,
                },
            )
            .unwrap();

        // Only register the source; leave the target absent.
        let mut registry = FragmentRegistry::new();
        registry.register(fa).unwrap();

        let gaps = GapDetector::scan(&composer, &registry);
        assert!(!gaps.is_empty(), "expected at least one gap");
        let gap = &gaps[0];
        assert_eq!(gap.target_fragment, fb_id);
        assert_eq!(gap.source_fragment, fa_id);
        assert!(gap
            .missing_fragment_descriptor
            .contracts
            .contains(&"needs:TokenStream".to_owned()));
    }

    #[test]
    fn no_gap_when_all_fragments_registered() {
        let mut composer = Composer::new();
        let fa = make_fragment("fa-present");
        let fb = make_fragment("fb-present");
        let fa_id = composer.add_fragment(fa.clone());
        let fb_id = composer.add_fragment(fb.clone());
        composer
            .add_dependency(
                &fa_id,
                &fb_id,
                DependencyEdge {
                    required_contracts: vec![],
                    min_assurance: 0,
                },
            )
            .unwrap();

        let mut registry = FragmentRegistry::new();
        registry.register(fa).unwrap();
        registry.register(fb).unwrap();

        let gaps = GapDetector::scan(&composer, &registry);
        assert!(
            gaps.is_empty(),
            "no gap expected when all fragments are registered"
        );
    }

    #[test]
    fn bridge_request_generated_from_gap() {
        let gap = GapReport {
            missing_fragment_descriptor: SemanticDescriptor {
                name: "missing".to_owned(),
                version: "1.0.0".to_owned(),
                coordinates: vec![],
                contracts: vec!["output:Embedding".to_owned()],
            },
            source_fragment: FragmentId::new("src"),
            target_fragment: FragmentId::new("tgt"),
        };
        let req = GapDetector::dispatch_bridge_request(&gap, "executor-claude");
        assert_eq!(req.executor_ref, "executor-claude");
        assert_eq!(req.gap.target_fragment, FragmentId::new("tgt"));
        assert!(!req.task_id.is_empty(), "task_id must be set");
    }
}
