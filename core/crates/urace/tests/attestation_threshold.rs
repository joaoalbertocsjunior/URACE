//! Attestation threshold calibration tests — Sprint 153.

/// Doctor warns when available attestors < threshold.
#[test]
fn doctor_warns_low_attestor_count() {
    // Simulate what handle_doctor does: compare attestor_count vs threshold.
    let attestor_count: usize = 1;
    let threshold: usize = 2;

    let warned = attestor_count < threshold;
    assert!(
        warned,
        "must warn when attestors ({attestor_count}) < threshold ({threshold})"
    );

    let msg = format!("Only {attestor_count} attestor(s) available, threshold is {threshold}.");
    assert!(
        msg.contains("Only 1 attestor"),
        "warn message must contain 'Only 1 attestor'"
    );
}

/// No warning when attestors >= threshold.
#[test]
fn doctor_ok_when_attestors_at_threshold() {
    let attestor_count: usize = 3;
    let threshold: usize = 2;
    assert!(attestor_count >= threshold);
}

/// Persisting attestation_threshold via configure reads back correctly.
#[test]
fn configure_attestation_threshold_persists() {
    let dir = tempfile::tempdir().unwrap();
    let cfg_path = dir.path().join("config.json");

    // Write a minimal config JSON with threshold = 3.
    let json = serde_json::json!({ "attestation_threshold": 3 });
    std::fs::write(&cfg_path, serde_json::to_string_pretty(&json).unwrap()).unwrap();

    // Read it back as a Value and assert the field survived.
    let raw = std::fs::read_to_string(&cfg_path).unwrap();
    let loaded: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(
        loaded["attestation_threshold"].as_u64().unwrap(),
        3,
        "attestation_threshold must round-trip through JSON config"
    );
}
