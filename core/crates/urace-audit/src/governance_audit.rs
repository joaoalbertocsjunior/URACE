//! Governance audit — records policy updates and violation events.
//!
//! Rust port of `governance_audit.py`.
//!
//! # HMAC-chained journal (G15)
//! [`GovernanceAuditLog`] persists every governance [`AuditEvent`] directly into
//! the same HMAC-chained [`urace_ledger::Journal`] used by the ledger subsystem.
//! Call [`GovernanceAuditLog::verify_chain`] to assert integrity end-to-end.

use crate::audit_kinds::AuditKind;
use crate::audit_ledger::{AuditError, AuditEvent, AuditLedger};
use serde_json::json;
use urace_ledger::{Journal, JournalError};

/// Convenience wrapper that records governance-specific audit events.
pub struct GovernanceAuditor<'a> {
    ledger: &'a AuditLedger,
    node_id: String,
}

impl<'a> GovernanceAuditor<'a> {
    pub fn new(ledger: &'a AuditLedger, node_id: impl Into<String>) -> Self {
        GovernanceAuditor {
            ledger,
            node_id: node_id.into(),
        }
    }

    pub fn record_policy_update(
        &self,
        policy_id: &str,
        old_generation: u64,
        new_generation: u64,
    ) -> Result<(), AuditError> {
        let evt = AuditEvent::new(
            AuditKind::PolicyUpdated,
            &self.node_id,
            json!({
                "policy_id": policy_id,
                "old_generation": old_generation,
                "new_generation": new_generation,
            }),
        )
        .with_target(policy_id);
        self.ledger.record(evt)
    }

    pub fn record_policy_violation(&self, policy_id: &str, reason: &str) -> Result<(), AuditError> {
        let evt = AuditEvent::new(
            AuditKind::PolicyViolation,
            &self.node_id,
            json!({
                "policy_id": policy_id,
                "reason": reason,
            }),
        )
        .with_target(policy_id);
        self.ledger.record(evt)
    }

    pub fn record_authority_decision(&self, action: &str, outcome: &str) -> Result<(), AuditError> {
        let evt = AuditEvent::new(
            AuditKind::AuthorityDecision,
            &self.node_id,
            json!({ "action": action, "outcome": outcome }),
        );
        self.ledger.record(evt)
    }

    /// M03 — record that a routing decision was taken for `job_id`.
    pub fn record_routing_decision(
        &self,
        job_id: &str,
        selected_provider: &str,
        candidates_considered: usize,
        reason: &str,
    ) -> Result<(), AuditError> {
        let evt = AuditEvent::new(
            AuditKind::RoutingDecision,
            &self.node_id,
            json!({
                "job_id": job_id,
                "selected_provider": selected_provider,
                "candidates_considered": candidates_considered,
                "reason": reason,
            }),
        )
        .with_target(job_id);
        self.ledger.record(evt)
    }

    /// M03 — record that a routing attempt was rejected.
    pub fn record_routing_rejected(
        &self,
        job_id: &str,
        reason: &str,
    ) -> Result<(), AuditError> {
        let evt = AuditEvent::new(
            AuditKind::RoutingRejected,
            &self.node_id,
            json!({ "job_id": job_id, "reason": reason }),
        )
        .with_target(job_id);
        self.ledger.record(evt)
    }
}

/// Journal kind string written for every governance audit entry.
const GOVERNANCE_AUDIT_KIND: &str = "governance_audit_event";

/// Governance audit log backed directly by the HMAC-chained [`Journal`].
///
/// Every call to [`record`][GovernanceAuditLog::record] appends a signed,
/// append-only entry.  [`verify_chain`][GovernanceAuditLog::verify_chain]
/// checks the full chain in one pass.
pub struct GovernanceAuditLog {
    journal: Journal,
}

impl GovernanceAuditLog {
    /// Open (or create) a governance audit log at `path`.
    pub fn open(
        path: impl AsRef<std::path::Path>,
        hmac_key: [u8; 32],
    ) -> Result<Self, JournalError> {
        let journal = Journal::open(path, hmac_key)?;
        Ok(GovernanceAuditLog { journal })
    }

    /// Append `event` to the HMAC-chained journal.
    pub fn record(&mut self, event: AuditEvent) -> Result<(), JournalError> {
        let payload = serde_json::to_value(&event)
            .map_err(|e| JournalError::Io(std::io::Error::other(e.to_string())))?;
        self.journal.append(GOVERNANCE_AUDIT_KIND, payload)?;
        Ok(())
    }

    /// Verify HMAC chain integrity over all appended entries.
    ///
    /// Returns `true` iff [`Journal::verify_integrity`] reports no violations.
    pub fn verify_chain(&self) -> bool {
        self.journal.verify_integrity().is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audit_kinds::AuditKind;
    use crate::audit_ledger::AuditLedger;

    const KEY: [u8; 32] = *b"governance-audit-key-00000000000";

    fn make_test_event() -> AuditEvent {
        AuditEvent::new(
            AuditKind::PolicyUpdated,
            "test-node",
            serde_json::json!({ "policy_id": "p1", "detail": "test" }),
        )
    }

    #[test]
    fn governance_event_appended_to_hmac_chain_verifies() {
        let dir = tempfile::tempdir().unwrap();
        let mut log =
            GovernanceAuditLog::open(dir.path().join("gov_chain.jsonl"), KEY).unwrap();
        log.record(make_test_event()).unwrap();
        log.record(make_test_event()).unwrap();
        assert!(log.verify_chain(), "HMAC chain must verify after two appends");
    }

    #[test]
    fn governance_audit_log_empty_journal_verifies() {
        let dir = tempfile::tempdir().unwrap();
        let log =
            GovernanceAuditLog::open(dir.path().join("empty.jsonl"), KEY).unwrap();
        assert!(log.verify_chain(), "empty journal must verify");
    }

    #[test]
    fn record_policy_update() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = AuditLedger::open(dir.path().join("gov.jsonl"), KEY).unwrap();
        let auditor = GovernanceAuditor::new(&ledger, "node-a");
        auditor
            .record_policy_update("fleet-policy-1", 0, 1)
            .unwrap();
        let events = ledger.all_events().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, AuditKind::PolicyUpdated);
    }

    #[test]
    fn record_violation() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = AuditLedger::open(dir.path().join("gov.jsonl"), KEY).unwrap();
        let auditor = GovernanceAuditor::new(&ledger, "node-a");
        auditor
            .record_policy_violation("fp-1", "generation stale")
            .unwrap();
        let events = ledger.all_events().unwrap();
        assert_eq!(events[0].kind, AuditKind::PolicyViolation);
    }

    #[test]
    fn record_routing_decision_logged() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = AuditLedger::open(dir.path().join("route.jsonl"), KEY).unwrap();
        let auditor = GovernanceAuditor::new(&ledger, "node-b");
        auditor
            .record_routing_decision("job-1", "provider-anthropic", 3, "highest score")
            .unwrap();
        let events = ledger.all_events().unwrap();
        assert_eq!(events[0].kind, AuditKind::RoutingDecision);
        assert_eq!(events[0].target.as_deref(), Some("job-1"));
    }

    #[test]
    fn record_routing_rejected_logged() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = AuditLedger::open(dir.path().join("route-rej.jsonl"), KEY).unwrap();
        let auditor = GovernanceAuditor::new(&ledger, "node-b");
        auditor
            .record_routing_rejected("job-2", "no available providers")
            .unwrap();
        let events = ledger.all_events().unwrap();
        assert_eq!(events[0].kind, AuditKind::RoutingRejected);
    }
}
