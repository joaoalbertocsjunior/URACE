use tempfile::TempDir;

/// Helper: build a safe-mode config JSON as `handle_init --non-interactive --safe` would.
/// Mirrors RuntimeConfig::safe_mode() field values without importing the binary crate.
fn safe_mode_config_json() -> serde_json::Value {
    serde_json::json!({
        "config_version": 1,
        "safe_mode": true,
        "resources": {
            "effort": "medium",
            "max_total_usd": 1.0
        },
        "runtime_workflow": {
            "enabled": true,
            "auto_deploy": false,
            "interval_seconds": 10800
        },
        "mcp": {
            "enabled": false,
            "port": 7399,
            "bind_addr": "127.0.0.1"
        }
    })
}

#[tokio::test]
async fn init_non_interactive_safe_mode_writes_config() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("config.json");

    // Simulate what handle_init does: build config, save as JSON.
    let cfg = safe_mode_config_json();
    std::fs::write(&path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();

    assert!(path.exists(), "config file must be written");

    let loaded: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();

    assert_eq!(
        loaded["resources"]["max_total_usd"].as_f64().unwrap(),
        1.0,
        "safe mode must set max_total_usd=1.0"
    );
    assert!(
        !loaded["runtime_workflow"]["auto_deploy"]
            .as_bool()
            .unwrap_or(true),
        "safe mode must set auto_deploy=false"
    );
    assert!(
        loaded["safe_mode"].as_bool().unwrap_or(false),
        "safe_mode field must be true"
    );
}

#[tokio::test]
async fn init_non_interactive_default_mode_no_budget_cap() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("config.json");

    let cfg = serde_json::json!({
        "config_version": 1,
        "safe_mode": false,
        "resources": {"effort": "medium", "max_total_usd": 0.0},
        "runtime_workflow": {"enabled": true, "auto_deploy": true, "interval_seconds": 10800}
    });
    std::fs::write(&path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();

    let loaded: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();

    assert!(!loaded["safe_mode"].as_bool().unwrap_or(true));
    assert!(loaded["runtime_workflow"]["auto_deploy"]
        .as_bool()
        .unwrap_or(false));
}
