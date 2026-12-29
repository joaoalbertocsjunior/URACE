//! Economic dispute reconciliation — ECO-SPEC-7.
//!
//! Disputes are opened by either party; resolution requires both peers to call
//! `resolve` (bilateral consent) or an authority override via `authority_resolve`.

use std::collections::HashMap;

// ── Types ─────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum DisputeStatus {
    Open,
    Resolved,
    Escalated,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Dispute {
    pub dispute_id: String,
    pub peer_a: String,
    pub peer_b: String,
    pub disputed_amount: u64,
    pub reason: String,
    pub status: DisputeStatus,
    pub resolution_note: Option<String>,
    pub opened_at_ms: u64,
    /// Peers that have confirmed resolution (must contain both peer_a and peer_b for bilateral close).
    pub resolved_by: Vec<String>,
}

#[derive(Debug, PartialEq)]
pub enum ReconciliationError {
    DisputeNotFound(String),
    AlreadyResolved,
    UnilateralResolveNotAllowed { missing_peer: String },
}

impl std::fmt::Display for ReconciliationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DisputeNotFound(id) => write!(f, "dispute not found: {id}"),
            Self::AlreadyResolved => write!(f, "dispute already resolved"),
            Self::UnilateralResolveNotAllowed { missing_peer } => {
                write!(
                    f,
                    "unilateral resolve not allowed; missing consent from {missing_peer}"
                )
            }
        }
    }
}

// ── Registry ──────────────────────────────────────────────────────────────────

/// Registry of open and closed economic disputes between peers.
#[derive(Debug, Default)]
pub struct ReconciliationRegistry {
    disputes: HashMap<String, Dispute>,
}

impl ReconciliationRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Open a new dispute. Returns the created `Dispute`.
    pub fn open_dispute(
        &mut self,
        peer_a: &str,
        peer_b: &str,
        disputed_amount: u64,
        reason: &str,
    ) -> Dispute {
        let now = now_ms();
        let dispute = Dispute {
            dispute_id: uuid::Uuid::now_v7().to_string(),
            peer_a: peer_a.to_owned(),
            peer_b: peer_b.to_owned(),
            disputed_amount,
            reason: reason.to_owned(),
            status: DisputeStatus::Open,
            resolution_note: None,
            opened_at_ms: now,
            resolved_by: Vec::new(),
        };
        self.disputes
            .insert(dispute.dispute_id.clone(), dispute.clone());
        dispute
    }

    /// Record one peer's consent to resolve `dispute_id`.
    ///
    /// Both `peer_a` and `peer_b` must call `resolve` (or `authority_resolve` may
    /// be used for override). Returns `Err(UnilateralResolveNotAllowed)` if the
    /// other peer has not yet consented.
    pub fn resolve(
        &mut self,
        dispute_id: &str,
        resolving_peer: &str,
        resolution_note: &str,
    ) -> Result<(), ReconciliationError> {
        let dispute = self
            .disputes
            .get_mut(dispute_id)
            .ok_or_else(|| ReconciliationError::DisputeNotFound(dispute_id.to_owned()))?;

        if dispute.status == DisputeStatus::Resolved {
            return Err(ReconciliationError::AlreadyResolved);
        }

        // Record this peer's consent (deduplicated).
        if !dispute.resolved_by.contains(&resolving_peer.to_owned()) {
            dispute.resolved_by.push(resolving_peer.to_owned());
        }

        // Both parties must have consented.
        let has_a = dispute.resolved_by.contains(&dispute.peer_a.clone());
        let has_b = dispute.resolved_by.contains(&dispute.peer_b.clone());

        if has_a && has_b {
            dispute.status = DisputeStatus::Resolved;
            dispute.resolution_note = Some(resolution_note.to_owned());
            return Ok(());
        }

        // Identify the missing peer for the error message.
        let missing = if !has_a {
            dispute.peer_a.clone()
        } else {
            dispute.peer_b.clone()
        };
        Err(ReconciliationError::UnilateralResolveNotAllowed {
            missing_peer: missing,
        })
    }

    /// Authority override — bypasses bilateral consent requirement.
    pub fn authority_resolve(
        &mut self,
        dispute_id: &str,
        resolution_note: &str,
    ) -> Result<(), ReconciliationError> {
        let dispute = self
            .disputes
            .get_mut(dispute_id)
            .ok_or_else(|| ReconciliationError::DisputeNotFound(dispute_id.to_owned()))?;
        if dispute.status == DisputeStatus::Resolved {
            return Err(ReconciliationError::AlreadyResolved);
        }
        dispute.status = DisputeStatus::Resolved;
        dispute.resolution_note = Some(resolution_note.to_owned());
        Ok(())
    }

    /// Escalate an open dispute.
    pub fn escalate(&mut self, dispute_id: &str) -> Result<(), ReconciliationError> {
        let dispute = self
            .disputes
            .get_mut(dispute_id)
            .ok_or_else(|| ReconciliationError::DisputeNotFound(dispute_id.to_owned()))?;
        if dispute.status == DisputeStatus::Resolved {
            return Err(ReconciliationError::AlreadyResolved);
        }
        dispute.status = DisputeStatus::Escalated;
        Ok(())
    }

    pub fn get(&self, dispute_id: &str) -> Option<&Dispute> {
        self.disputes.get(dispute_id)
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_dispute_creates_open_record() {
        let mut reg = ReconciliationRegistry::new();
        let d = reg.open_dispute("alice", "bob", 500, "fee disagreement");
        assert_eq!(d.status, DisputeStatus::Open);
        assert_eq!(d.peer_a, "alice");
        assert_eq!(d.peer_b, "bob");
        assert_eq!(d.disputed_amount, 500);
    }

    #[test]
    fn unilateral_resolve_returns_error() {
        let mut reg = ReconciliationRegistry::new();
        let d = reg.open_dispute("alice", "bob", 100, "reason");
        // Only alice consents — should fail.
        let err = reg
            .resolve(&d.dispute_id, "alice", "alice's note")
            .unwrap_err();
        assert!(matches!(
            err,
            ReconciliationError::UnilateralResolveNotAllowed { .. }
        ));
        // Dispute remains Open.
        assert_eq!(reg.get(&d.dispute_id).unwrap().status, DisputeStatus::Open);
    }

    #[test]
    fn bilateral_resolve_succeeds() {
        let mut reg = ReconciliationRegistry::new();
        let d = reg.open_dispute("alice", "bob", 200, "reason");
        reg.resolve(&d.dispute_id, "alice", "note").unwrap_err(); // still needs bob
        reg.resolve(&d.dispute_id, "bob", "agreed").unwrap();
        assert_eq!(
            reg.get(&d.dispute_id).unwrap().status,
            DisputeStatus::Resolved
        );
    }

    #[test]
    fn authority_override_resolves_without_bilateral() {
        let mut reg = ReconciliationRegistry::new();
        let d = reg.open_dispute("alice", "bob", 300, "reason");
        reg.authority_resolve(&d.dispute_id, "governance override")
            .unwrap();
        assert_eq!(
            reg.get(&d.dispute_id).unwrap().status,
            DisputeStatus::Resolved
        );
    }

    #[test]
    fn resolve_already_resolved_returns_error() {
        let mut reg = ReconciliationRegistry::new();
        let d = reg.open_dispute("alice", "bob", 50, "reason");
        reg.authority_resolve(&d.dispute_id, "override").unwrap();
        let err = reg.authority_resolve(&d.dispute_id, "again").unwrap_err();
        assert_eq!(err, ReconciliationError::AlreadyResolved);
    }

    #[test]
    fn escalate_open_dispute() {
        let mut reg = ReconciliationRegistry::new();
        let d = reg.open_dispute("alice", "bob", 400, "reason");
        reg.escalate(&d.dispute_id).unwrap();
        assert_eq!(
            reg.get(&d.dispute_id).unwrap().status,
            DisputeStatus::Escalated
        );
    }

    #[test]
    fn dispute_id_is_uuid_v7() {
        let mut reg = ReconciliationRegistry::new();
        let d = reg.open_dispute("a", "b", 1, "r");
        assert_eq!(d.dispute_id.len(), 36);
        assert_eq!(d.dispute_id.chars().nth(14), Some('7'));
    }
}
