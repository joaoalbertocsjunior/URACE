//! Gap detection: finds missing bridge capabilities in a composition chain
//! and models the bridge fragments that executors can produce to fill them.

use crate::capability::{Capability, Fragment, SemanticDescriptor};
use crate::composition::CompositionEngine;

/// A detected capability gap: A and C exist but no B bridges A's outputs to C's inputs.
#[derive(Debug, Clone)]
pub struct CapabilityGap {
    /// Source capability (A).
    pub from_capability_id: String,
    /// Target capability (C).
    pub to_capability_id: String,
    /// Human-readable description of what the missing bridge should do.
    pub missing_function: String,
    pub gap_id: String,
}

pub struct GapDetector;

impl GapDetector {
    /// Scan a slice of capabilities for unresolvable composition chains.
    ///
    /// A gap is recorded when: A has at least one output, C has at least one input,
    /// some of C's inputs are not covered by A's outputs, and no registered capability
    /// B transforms A's outputs into C's needed inputs.
    pub fn detect_gaps(
        _engine: &CompositionEngine,
        capabilities: &[&Capability],
    ) -> Vec<CapabilityGap> {
        let mut gaps = vec![];
        for a in capabilities {
            for c in capabilities {
                if a.id == c.id {
                    continue;
                }
                let a_outputs: std::collections::HashSet<&str> =
                    a.contract.outputs.iter().map(|o| o.type_name.as_str()).collect();
                let c_inputs: std::collections::HashSet<&str> =
                    c.contract.inputs.iter().map(|i| i.type_name.as_str()).collect();

                // Only meaningful when both sides have types defined.
                if a_outputs.is_empty() || c_inputs.is_empty() {
                    continue;
                }

                // Which of C's inputs are not directly satisfied by A's outputs?
                let needed_by_c: Vec<&str> = c_inputs
                    .iter()
                    .filter(|t| !a_outputs.contains(*t))
                    .copied()
                    .collect();

                if needed_by_c.is_empty() {
                    // A already satisfies all of C's inputs — no gap.
                    continue;
                }

                // Check if any existing capability acts as a bridge.
                let bridged = capabilities.iter().any(|b| {
                    b.id != a.id
                        && b.id != c.id
                        && b.contract
                            .inputs
                            .iter()
                            .any(|i| a_outputs.contains(i.type_name.as_str()))
                        && b.contract
                            .outputs
                            .iter()
                            .any(|o| c_inputs.contains(o.type_name.as_str()))
                });

                if !bridged {
                    let mut a_out_sorted: Vec<&str> = a_outputs.iter().copied().collect();
                    a_out_sorted.sort();
                    let mut c_in_sorted: Vec<&str> = c_inputs.iter().copied().collect();
                    c_in_sorted.sort();
                    gaps.push(CapabilityGap {
                        from_capability_id: a.id.clone(),
                        to_capability_id: c.id.clone(),
                        missing_function: format!(
                            "Bridge: transform {:?} → {:?}",
                            a_out_sorted, c_in_sorted
                        ),
                        gap_id: uuid::Uuid::now_v7().to_string(),
                    });
                }
            }
        }
        gaps
    }
}

/// A bridge Fragment produced by an executor to fill a detected gap.
#[derive(Debug, Clone)]
pub struct BridgeFragment {
    pub gap_id: String,
    pub fragment: Fragment,
    /// Identity of the executor that produced this bridge.
    pub produced_by_executor: String,
    /// Peer to credit in the Economic Ledger.
    pub attribution_peer: String,
}

impl BridgeFragment {
    pub fn new(gap: &CapabilityGap, produced_by: &str, attribution: &str) -> Self {
        let short_id = &gap.gap_id[..8];
        let mut frag = Fragment::new(
            &gap.from_capability_id,
            &format!("bridge-{}", short_id),
        );
        frag.semantic_descriptor = SemanticDescriptor {
            domain: "bridge".to_owned(),
            function: gap.missing_function.clone(),
            ..Default::default()
        };
        frag.is_minimal = true;
        Self {
            gap_id: gap.gap_id.clone(),
            fragment: frag,
            produced_by_executor: produced_by.to_owned(),
            attribution_peer: attribution.to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::{Capability, ContractParam};
    use crate::composition::CompositionEngine;

    fn cap_with_io(name: &str, inputs: &[&str], outputs: &[&str]) -> Capability {
        let mut cap = Capability::new(name, "1.0.0", name);
        for t in inputs {
            cap.contract.inputs.push(ContractParam {
                name: t.to_string(),
                type_name: t.to_string(),
                required: true,
            });
        }
        for t in outputs {
            cap.contract.outputs.push(ContractParam {
                name: t.to_string(),
                type_name: t.to_string(),
                required: true,
            });
        }
        cap
    }

    #[test]
    fn test_gap_detected_when_no_bridge() {
        let engine = CompositionEngine::new();
        let a = cap_with_io("A", &[], &["token"]);
        let c = cap_with_io("C", &["embedding"], &["label"]);
        let caps: Vec<&Capability> = vec![&a, &c];
        let gaps = GapDetector::detect_gaps(&engine, &caps);
        // A outputs token, C needs embedding — no bridge exists.
        assert!(!gaps.is_empty());
        assert!(gaps
            .iter()
            .any(|g| g.from_capability_id == a.id && g.to_capability_id == c.id));
    }

    #[test]
    fn test_no_gap_when_bridge_exists() {
        let engine = CompositionEngine::new();
        let a = cap_with_io("A", &[], &["token"]);
        // B transforms token → embedding
        let b = cap_with_io("B", &["token"], &["embedding"]);
        let c = cap_with_io("C", &["embedding"], &["label"]);
        let caps: Vec<&Capability> = vec![&a, &b, &c];
        let gaps = GapDetector::detect_gaps(&engine, &caps);
        // A→C is bridged by B
        let a_to_c_gap = gaps
            .iter()
            .find(|g| g.from_capability_id == a.id && g.to_capability_id == c.id);
        assert!(a_to_c_gap.is_none());
    }

    #[test]
    fn test_bridge_fragment_new() {
        let engine = CompositionEngine::new();
        let a = cap_with_io("A", &[], &["token"]);
        let c = cap_with_io("C", &["embedding"], &["label"]);
        let caps: Vec<&Capability> = vec![&a, &c];
        let gaps = GapDetector::detect_gaps(&engine, &caps);
        assert!(!gaps.is_empty());
        let gap = &gaps[0];
        let bridge = BridgeFragment::new(gap, "executor-1", "peer-abc");
        assert_eq!(bridge.gap_id, gap.gap_id);
        assert_eq!(bridge.produced_by_executor, "executor-1");
        assert_eq!(bridge.attribution_peer, "peer-abc");
        assert!(bridge.fragment.is_minimal);
        assert_eq!(bridge.fragment.semantic_descriptor.domain, "bridge");
    }
}
