//! Executor gap-bridging — detect missing capability dependencies and emit BridgeRequests.

use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::capability::CapabilityId;
use crate::capability_token::CapabilityToken;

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
    /// Signed authority token — must be verified before executor dispatch.
    pub authority_token: CapabilityToken,
}

impl BridgeRequest {
    pub fn from_gap(gap: CapabilityGap, authority_token: CapabilityToken) -> Self {
        Self {
            gap,
            work_id: uuid::Uuid::now_v7().to_string(),
            authority_token,
        }
    }
}

/// Scan dependency edges for gaps and produce BridgeRequests.
pub fn detect_gaps(
    registered_ids: &std::collections::HashSet<CapabilityId>,
    dependency_edges: &[(CapabilityId, CapabilityId)], // (from, to)
    authority_token: CapabilityToken,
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
                authority_token.clone(),
            ));
        }
    }
    gaps
}

/// Verify and dispatch a `BridgeRequest`.
///
/// Returns `Err` if the embedded `authority_token` has expired or carries an
/// invalid signature; in that case the bridge request is dropped and a WARN is
/// emitted — no executor task is started.
pub fn dispatch_bridge_request(bridge_req: &BridgeRequest) -> Result<(), String> {
    let now_unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    if let Err(e) = bridge_req.authority_token.verify(now_unix) {
        tracing::warn!(error = %e, "bridge request rejected: invalid capability token");
        return Err(e);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn expired_token() -> CapabilityToken {
        CapabilityToken {
            subject: "executor".into(),
            resource: "task:1".into(),
            expires_at_unix: 0,
            issuer_pubkey_hex: "a".repeat(64),
            signature_hex: "b".repeat(128),
        }
    }

    fn placeholder_token() -> CapabilityToken {
        // A token with a far-future expiry and placeholder (unverifiable) sig fields.
        // Used by tests that do not exercise signature validation.
        CapabilityToken {
            subject: "executor".into(),
            resource: "task:test".into(),
            expires_at_unix: u64::MAX,
            issuer_pubkey_hex: "a".repeat(64),
            signature_hex: "b".repeat(128),
        }
    }

    #[test]
    fn test_gap_detected_for_missing_dependency() {
        let mut registered: HashSet<CapabilityId> = HashSet::new();
        registered.insert("cap_a".to_owned());
        // cap_a depends on cap_b, but cap_b is not registered
        let edges = vec![("cap_a".to_owned(), "cap_b".to_owned())];
        let gaps = detect_gaps(&registered, &edges, placeholder_token());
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
        let gaps = detect_gaps(&registered, &edges, placeholder_token());
        assert!(gaps.is_empty());
    }

    #[test]
    fn test_bridge_request_has_uuid_v7_work_id() {
        let gap = CapabilityGap {
            requester_id: "req".to_owned(),
            missing_id: "missing".to_owned(),
            description: "test gap".to_owned(),
        };
        let req = BridgeRequest::from_gap(gap, placeholder_token());
        let parsed = uuid::Uuid::parse_str(&req.work_id).expect("work_id must be valid UUID");
        assert_eq!(parsed.get_version_num(), 7, "work_id must be UUID v7");
    }

    #[test]
    fn dispatch_rejects_expired_token() {
        let gap = CapabilityGap {
            requester_id: "req".to_owned(),
            missing_id: "missing".to_owned(),
            description: "test".to_owned(),
        };
        let req = BridgeRequest::from_gap(gap, expired_token());
        assert!(dispatch_bridge_request(&req).is_err());
    }
}
