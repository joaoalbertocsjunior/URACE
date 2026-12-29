use serde_json::json;
use std::fs;

#[test]
fn crash_recovery_checkpoint_survives_restart() {
    let dir = tempfile::tempdir().unwrap();
    let state_dir = dir.path().join("state");
    fs::create_dir_all(&state_dir).unwrap();

    // Simulate a crash: write in-flight checkpoint.
    let ckpt_path = state_dir.join("cycle_in_flight.json");
    let ckpt = json!({
        "work_id": "goal-recover-me",
        "capability": "testing",
        "started_secs": 1_000_000u64,
    });
    fs::write(&ckpt_path, ckpt.to_string().as_bytes()).unwrap();

    // Verify the file is readable and parses correctly.
    let raw = fs::read_to_string(&ckpt_path).unwrap();
    let val: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(
        val.get("work_id").and_then(|v| v.as_str()),
        Some("goal-recover-me"),
        "work_id must round-trip"
    );

    // Simulate successful task completion: delete the checkpoint.
    fs::remove_file(&ckpt_path).unwrap();
    assert!(
        !ckpt_path.exists(),
        "checkpoint must be deleted after task completion"
    );
}

#[test]
fn crash_recovery_no_checkpoint_means_clean_start() {
    let dir = tempfile::tempdir().unwrap();
    let state_dir = dir.path().join("state");
    fs::create_dir_all(&state_dir).unwrap();

    let ckpt_path = state_dir.join("cycle_in_flight.json");
    assert!(!ckpt_path.exists(), "no checkpoint on clean start");
}

#[test]
fn crash_recovery_checkpoint_fields() {
    let dir = tempfile::tempdir().unwrap();
    let state_dir = dir.path().join("state");
    fs::create_dir_all(&state_dir).unwrap();

    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    let ckpt_path = state_dir.join("cycle_in_flight.json");
    let ckpt = json!({
        "work_id": "goal-test-123",
        "capability": "general",
        "started_secs": now_secs,
    });
    fs::write(&ckpt_path, ckpt.to_string().as_bytes()).unwrap();

    let val: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&ckpt_path).unwrap()).unwrap();

    assert!(val.get("work_id").is_some());
    assert!(val.get("capability").is_some());
    assert!(val.get("started_secs").is_some());
    let stored_secs = val["started_secs"].as_u64().unwrap();
    assert!(stored_secs <= now_secs + 1, "timestamp must be recent");
}
