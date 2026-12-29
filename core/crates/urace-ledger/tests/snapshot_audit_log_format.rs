//! M3 — Snapshot test for audit log entry JSON serialization format.

use urace_ledger::RoiEntry;

#[test]
fn roi_entry_json_snapshot() {
    let entry =
        RoiEntry::new("test-claim-001", "goal-42", 0.05, 0.75).with_kpi("test_pass_rate", 0.12);

    // Serialize to a canonical JSON value with the timestamp zeroed so the
    // snapshot is deterministic across runs.
    let mut value = serde_json::to_value(&entry).expect("serialization must succeed");
    value["timestamp_secs"] = serde_json::json!(0u64);

    insta::assert_json_snapshot!(value);
}

#[test]
fn roi_entry_field_names_stable() {
    let entry = RoiEntry::new("claim-002", "goal-99", 0.10, 0.50);
    let value = serde_json::to_value(&entry).expect("serialization must succeed");

    // Key names are part of the wire format — assert they are stable.
    assert!(
        value.get("contribution_id").is_some(),
        "contribution_id field must be present"
    );
    assert!(
        value.get("goal_id").is_some(),
        "goal_id field must be present"
    );
    assert!(
        value.get("execution_cost_usd").is_some(),
        "execution_cost_usd field must be present"
    );
    assert!(
        value.get("quality_delta").is_some(),
        "quality_delta field must be present"
    );
    assert!(
        value.get("kpi_improvement").is_some(),
        "kpi_improvement field must be present"
    );
    assert!(
        value.get("timestamp_secs").is_some(),
        "timestamp_secs field must be present"
    );
}
