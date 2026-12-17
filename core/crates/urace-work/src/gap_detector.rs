//! Executor gap-bridging — detect missing capability dependencies and emit BridgeRequests.

use serde::{Deserialize, Serialize};

use crate::capability::CapabilityId;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapabilityGap {
    /// The capability that requires a missing dependency.
    pub requester_id: CapabilityId,
    /// The missing capability that needs to be bridged.
    pub missing_id: CapabilityId,
    /// Human-readable description of what's needed.
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BridgeRequest {
    pub gap: CapabilityGap,
    /// UUID v7 work ID for the bridge execution.
    pub work_id: String,
    /// Authority grant reference required to dispatch.
    pub authority_ref: String,
}

impl BridgeRequest {
    pub fn from_gap(gap: CapabilityGap, authority_ref: &str) -> Self {
        Self {
            gap,
            work_id: uuid::Uuid::now_v7().to_string(),
            authority_ref: authority_ref.to_owned(),
        }
    }
}

/// Scan dependency edges for gaps and produce BridgeRequests.
pub fn detect_gaps(
    registered_ids: &std::collections::HashSet<CapabilityId>,
    dependency_edges: &[(CapabilityId, CapabilityId)], // (from, to)
    authority_ref: &str,
) -> Vec<BridgeRequest> {
    let mut gaps = vec![];
    let mut seen_missing: std::collections::HashSet<CapabilityId> =
        std::collections::HashSet::new();
    for (from_id, to_id) in dependency_edges {
        if !registered_ids.contains(to_id) && seen_missing.insert(to_id.clone()) {
            gaps.push(BridgeRequest::from_gap(
                CapabilityGap {
                    requester_id: from_id.clone(),
                    missing_id: to_id.clone(),
                    description: format!(
                        "'{}' requires '{}' which is not available",
                        from_id, to_id
                    ),
                },
                authority_ref,
            ));
        }
    }
    gaps
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn test_gap_detected_for_missing_dependency() {
        let mut registered: HashSet<CapabilityId> = HashSet::new();
        registered.insert("cap_a".to_owned());
        // cap_a depends on cap_b, but cap_b is not registered
        let edges = vec![("cap_a".to_owned(), "cap_b".to_owned())];
        let gaps = detect_gaps(&registered, &edges, "auth-ref-001");
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].gap.missing_id, "cap_b");
        assert_eq!(gaps[0].gap.requester_id, "cap_a");
    }

    #[test]
    fn test_no_gap_when_all_registered() {
        let mut registered: HashSet<CapabilityId> = HashSet::new();
        registered.insert("cap_a".to_owned());
        registered.insert("cap_b".to_owned());
        let edges = vec![("cap_a".to_owned(), "cap_b".to_owned())];
        let gaps = detect_gaps(&registered, &edges, "auth-ref-001");
        assert!(gaps.is_empty());
    }

    #[test]
    fn test_bridge_request_has_uuid_v7_work_id() {
        let gap = CapabilityGap {
            requester_id: "req".to_owned(),
            missing_id: "missing".to_owned(),
            description: "test gap".to_owned(),
        };
        let req = BridgeRequest::from_gap(gap, "auth-ref-xyz");
        let parsed = uuid::Uuid::parse_str(&req.work_id).expect("work_id must be valid UUID");
        assert_eq!(parsed.get_version_num(), 7, "work_id must be UUID v7");
    }
}
