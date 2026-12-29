//! Sprint 194 — Settlement rail configure CLI tests.

use tempfile::TempDir;
use urace::cli_settlement::configure_settlement_rail_to_file;

#[test]
fn settle_configure_sets_rail() {
    let dir = TempDir::new().unwrap();
    let config_path = dir.path().join("config.json");

    // Write rail = "none" to the config file.
    configure_settlement_rail_to_file(&config_path, "none")
        .expect("configure_settlement_rail_to_file must succeed");

    // Assert the config file contains settlement_rail = "none".
    let content = std::fs::read_to_string(&config_path).expect("config file must exist");
    assert!(
        content.contains(r#""settlement_rail": "none""#)
            || content.contains("settlement_rail = \"none\""),
        "config must contain settlement_rail = none, got:\n{content}"
    );

    // Assert no fingerprint auto-deletion occurred.
    let fingerprint = dir
        .path()
        .join("state")
        .join("settlement_config.fingerprint");
    assert!(
        !fingerprint.exists(),
        "fingerprint must NOT be auto-deleted; operator must acknowledge manually"
    );
}

#[test]
fn settle_configure_rejects_unknown_rail() {
    let dir = TempDir::new().unwrap();
    let config_path = dir.path().join("config.json");
    let result = configure_settlement_rail_to_file(&config_path, "bitcoin");
    assert!(result.is_err(), "unknown rail must return Err");
}
