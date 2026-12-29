use urace_goals::{Goal, GoalStatus, GoalStore};

fn open_store(dir: &tempfile::TempDir) -> GoalStore {
    GoalStore::open(dir.path().join("goals.jsonl"), [0u8; 32]).unwrap()
}

#[test]
fn goal_provenance_fields_populated() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&dir);

    let goal = Goal {
        goal_id: "prov-1".to_string(),
        title: "Track provenance".to_string(),
        scope: "testing".to_string(),
        status: GoalStatus::Pending,
        created_at: "0".to_string(),
        created_by: Some("intent_parser".to_string()),
        intent_id: Some("intent-abc".to_string()),
        parent_goal_id: Some("parent-goal-1".to_string()),
        evidence_record_ids: vec!["ev-001".to_string(), "ev-002".to_string()],
        authority_grant_id: Some("grant-xyz".to_string()),
        ..Default::default()
    };
    store.create(goal).unwrap();

    let stored = store.get("prov-1").expect("goal must exist");
    assert_eq!(stored.created_by.as_deref(), Some("intent_parser"));
    assert_eq!(stored.intent_id.as_deref(), Some("intent-abc"));
    assert_eq!(stored.parent_goal_id.as_deref(), Some("parent-goal-1"));
    assert_eq!(stored.evidence_record_ids, vec!["ev-001", "ev-002"]);
    assert_eq!(stored.authority_grant_id.as_deref(), Some("grant-xyz"));
}

#[test]
fn goal_provenance_defaults_to_none() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&dir);

    let goal = Goal {
        goal_id: "prov-2".to_string(),
        title: "No provenance".to_string(),
        scope: "testing".to_string(),
        status: GoalStatus::Pending,
        created_at: "0".to_string(),
        ..Default::default()
    };
    store.create(goal).unwrap();

    let stored = store.get("prov-2").expect("goal must exist");
    assert!(
        stored.created_by.is_none(),
        "created_by must default to None"
    );
    assert!(stored.intent_id.is_none());
    assert!(stored.parent_goal_id.is_none());
    assert!(stored.evidence_record_ids.is_empty());
    assert!(stored.authority_grant_id.is_none());
}

#[test]
fn set_evidence_records_attaches_ids() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&dir);

    let goal = Goal {
        goal_id: "prov-3".to_string(),
        title: "Evidence test".to_string(),
        scope: "testing".to_string(),
        status: GoalStatus::Pending,
        created_at: "0".to_string(),
        ..Default::default()
    };
    store.create(goal).unwrap();

    store
        .set_evidence_records("prov-3", vec!["ev-aaa".to_string(), "ev-bbb".to_string()])
        .unwrap();

    let stored = store.get("prov-3").expect("goal must exist");
    assert_eq!(stored.evidence_record_ids, vec!["ev-aaa", "ev-bbb"]);
}

#[test]
fn goal_provenance_roundtrips_via_journal() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("goals.jsonl");

    {
        let store = GoalStore::open(&path, [0u8; 32]).unwrap();
        let goal = Goal {
            goal_id: "prov-4".to_string(),
            title: "Roundtrip provenance".to_string(),
            scope: "net".to_string(),
            status: GoalStatus::Pending,
            created_at: "0".to_string(),
            created_by: Some("auto_goal_engine".to_string()),
            intent_id: Some("int-99".to_string()),
            ..Default::default()
        };
        store.create(goal).unwrap();
    }

    // Re-open and verify provenance survived journal replay.
    let store2 = GoalStore::open(&path, [0u8; 32]).unwrap();
    let stored = store2.get("prov-4").expect("goal must survive replay");
    assert_eq!(stored.created_by.as_deref(), Some("auto_goal_engine"));
    assert_eq!(stored.intent_id.as_deref(), Some("int-99"));
}
