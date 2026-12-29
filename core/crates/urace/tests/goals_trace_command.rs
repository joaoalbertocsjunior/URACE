use urace_audit_types::{AuditEvent, AuditKind};
use urace_goals::{Goal, GoalStatus, GoalStore};

fn open_store(state_dir: &std::path::Path) -> GoalStore {
    GoalStore::open(state_dir.join("goals.jsonl"), [0u8; 32]).unwrap()
}

#[test]
fn goals_trace_returns_provenance_fields() {
    let dir = tempfile::tempdir().unwrap();
    let state_dir = dir.path().join("state");
    std::fs::create_dir_all(&state_dir).unwrap();

    let store = open_store(&state_dir);
    let audit = urace_audit::AuditLedger::open(state_dir.join("audit.jsonl"), [0u8; 32]).unwrap();

    // Create goal with provenance fields.
    let goal = Goal {
        goal_id: "trace-g1".to_string(),
        title: "Trace test goal".to_string(),
        scope: "testing".to_string(),
        status: GoalStatus::Pending,
        created_at: "0".to_string(),
        created_by: Some("intent_parser".to_string()),
        intent_id: Some("intent-trace-1".to_string()),
        evidence_record_ids: vec!["ev-t1".to_string()],
        authority_grant_id: Some("grant-t1".to_string()),
        ..Default::default()
    };
    store.create(goal).unwrap();

    // Emit audit events.
    audit
        .record(AuditEvent::new(
            AuditKind::GoalCreatedByIntent,
            "daemon",
            serde_json::json!({
                "goal_id": "trace-g1",
                "intent_id": "intent-trace-1",
                "created_by": "intent_parser",
            }),
        ))
        .unwrap();
    audit
        .record(AuditEvent::new(
            AuditKind::GoalAcceptedByEvidence,
            "daemon",
            serde_json::json!({
                "goal_id": "trace-g1",
                "evidence_record_ids": ["ev-t1"],
                "accepted_state_contribution_id": "cid-trace-1",
                "quality_score": 0.88,
            }),
        ))
        .unwrap();

    // Verify goal fields.
    let g = store.get("trace-g1").expect("goal must exist");
    assert_eq!(g.created_by.as_deref(), Some("intent_parser"));
    assert_eq!(g.intent_id.as_deref(), Some("intent-trace-1"));
    assert_eq!(g.evidence_record_ids, vec!["ev-t1"]);
    assert_eq!(g.authority_grant_id.as_deref(), Some("grant-t1"));

    // Verify audit events.
    let events = audit.all_events().unwrap();
    let created_ev = events
        .iter()
        .find(|e| e.kind == AuditKind::GoalCreatedByIntent)
        .unwrap();
    let accepted_ev = events
        .iter()
        .find(|e| e.kind == AuditKind::GoalAcceptedByEvidence)
        .unwrap();

    assert_eq!(
        created_ev.details.get("intent_id").and_then(|v| v.as_str()),
        Some("intent-trace-1")
    );
    assert_eq!(
        accepted_ev
            .details
            .get("accepted_state_contribution_id")
            .and_then(|v| v.as_str()),
        Some("cid-trace-1")
    );
    assert!(
        (accepted_ev
            .details
            .get("quality_score")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0)
            - 0.88)
            .abs()
            < f64::EPSILON
    );
}

#[test]
fn goals_trace_goal_not_found_returns_none() {
    let dir = tempfile::tempdir().unwrap();
    let state_dir = dir.path().join("state");
    std::fs::create_dir_all(&state_dir).unwrap();
    let store = open_store(&state_dir);

    let result = store.get("nonexistent-goal");
    assert!(result.is_none(), "get on unknown goal_id must return None");
}
