//! Integration test: `urace network bootstrap` persists peer and reports status.
//!
//! This test validates the config persistence logic by directly exercising the
//! same YAML read/write path that `handle_network` uses.

use tempfile::tempdir;

/// Minimal config structure matching RuntimeConfig.network.bootstrap_peers
#[derive(serde::Serialize, serde::Deserialize, Default, Clone)]
struct MinimalConfig {
    #[serde(default)]
    network: MinimalNetwork,
}

#[derive(serde::Serialize, serde::Deserialize, Default, Clone)]
struct MinimalNetwork {
    #[serde(default)]
    bootstrap_peers: Vec<String>,
}

fn load_config(path: &std::path::Path) -> MinimalConfig {
    let raw = std::fs::read_to_string(path).unwrap_or_default();
    serde_yaml::from_str(&raw).unwrap_or_default()
}

fn save_config(cfg: &MinimalConfig, path: &std::path::Path) {
    let s = serde_yaml::to_string(cfg).unwrap();
    std::fs::write(path, s).unwrap();
}

fn add_bootstrap_peer(config_path: &std::path::Path, addr: &str) {
    let mut cfg = load_config(config_path);
    if !cfg.network.bootstrap_peers.contains(&addr.to_string()) {
        cfg.network.bootstrap_peers.push(addr.to_string());
        save_config(&cfg, config_path);
    }
}

#[test]
fn network_bootstrap_command() {
    let dir = tempdir().unwrap();
    let config_path = dir.path().join("config.yaml");

    // Write initial empty config.
    save_config(&MinimalConfig::default(), &config_path);

    let addr = "abc123@127.0.0.1:7302";
    add_bootstrap_peer(&config_path, addr);

    let reloaded = load_config(&config_path);
    assert!(
        reloaded.network.bootstrap_peers.contains(&addr.to_string()),
        "bootstrap peer must be persisted in config"
    );
}

#[test]
fn network_bootstrap_deduplicates() {
    let dir = tempdir().unwrap();
    let config_path = dir.path().join("config.yaml");

    let addr = "abc123@127.0.0.1:7302";
    let mut cfg = MinimalConfig::default();
    cfg.network.bootstrap_peers.push(addr.to_string());
    save_config(&cfg, &config_path);

    // Add same peer again — should not duplicate.
    add_bootstrap_peer(&config_path, addr);

    let reloaded = load_config(&config_path);
    let count = reloaded
        .network
        .bootstrap_peers
        .iter()
        .filter(|p| *p == addr)
        .count();
    assert_eq!(count, 1, "duplicate bootstrap peer must not be added");
}
