use urace_audit_types::{AuditEvent, AuditKind};
use urace_goals::{Goal, GoalStatus, GoalStore};

fn open_store(dir: &tempfile::TempDir) -> GoalStore {
    GoalStore::open(dir.path().join("goals.jsonl"), [0u8; 32]).unwrap()
}

fn open_audit(dir: &tempfile::TempDir) -> urace_audit::AuditLedger {
    urace_audit::AuditLedger::open(dir.path().join("audit.jsonl"), [0u8; 32]).unwrap()
}

#[test]
fn goal_created_by_intent_event_emitted() {
    let dir = tempfile::tempdir().unwrap();
    let audit = open_audit(&dir);

    let goal_id = "intent-goal-1";
    let intent_id = "int-aaa";

    // Emit GoalCreatedByIntent audit event (as work_dispatch or intent flow would do).
    audit
        .record(AuditEvent::new(
            AuditKind::GoalCreatedByIntent,
            "daemon",
            serde_json::json!({
                "goal_id": goal_id,
                "intent_id": intent_id,
                "intent_text": "add retry logic to network module",
                "authority_grant_id": "grant-001",
                "created_by": "intent_parser",
            }),
        ))
        .unwrap();

    // Verify event is retrievable.
    let events = audit.all_events().unwrap();
    let ev = events
        .iter()
        .find(|e| e.kind == AuditKind::GoalCreatedByIntent)
        .unwrap();
    assert_eq!(
        ev.details.get("goal_id").and_then(|v| v.as_str()),
        Some(goal_id)
    );
    assert_eq!(
        ev.details.get("intent_id").and_then(|v| v.as_str()),
        Some(intent_id)
    );
}

#[test]
fn goal_accepted_by_evidence_event_emitted() {
    let dir = tempfile::tempdir().unwrap();
    let audit = open_audit(&dir);

    let goal_id = "evidence-goal-2";
    let contribution_id = "cid-xyz";

    audit
        .record(AuditEvent::new(
            AuditKind::GoalAcceptedByEvidence,
            "daemon",
            serde_json::json!({
                "goal_id": goal_id,
                "evidence_record_ids": ["ev-001", "ev-002"],
                "accepted_state_contribution_id": contribution_id,
                "quality_score": 0.91,
            }),
        ))
        .unwrap();

    let events = audit.all_events().unwrap();
    let ev = events
        .iter()
        .find(|e| e.kind == AuditKind::GoalAcceptedByEvidence)
        .unwrap();
    assert_eq!(
        ev.details.get("goal_id").and_then(|v| v.as_str()),
        Some(goal_id)
    );
    assert_eq!(
        ev.details.get("quality_score").and_then(|v| v.as_f64()),
        Some(0.91)
    );
}

#[test]
fn both_provenance_events_in_same_journal() {
    let dir = tempfile::tempdir().unwrap();
    let audit = open_audit(&dir);

    audit
        .record(AuditEvent::new(
            AuditKind::GoalCreatedByIntent,
            "daemon",
            serde_json::json!({ "goal_id": "g-both", "intent_id": "i-1" }),
        ))
        .unwrap();

    audit
        .record(AuditEvent::new(
            AuditKind::GoalAcceptedByEvidence,
            "daemon",
            serde_json::json!({ "goal_id": "g-both", "quality_score": 0.85 }),
        ))
        .unwrap();

    let events = audit.all_events().unwrap();
    let created_count = events
        .iter()
        .filter(|e| e.kind == AuditKind::GoalCreatedByIntent)
        .count();
    let accepted_count = events
        .iter()
        .filter(|e| e.kind == AuditKind::GoalAcceptedByEvidence)
        .count();
    assert_eq!(created_count, 1, "one GoalCreatedByIntent event");
    assert_eq!(accepted_count, 1, "one GoalAcceptedByEvidence event");
}
