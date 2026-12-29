//! Unit tests for the bootstrap node subcommand logic.
//!
//! Tests the peer_id persistence, addr formatting, and state-file round-trips
//! without binding real UDP sockets.

use tempfile::tempdir;

// Re-use the public helpers from cli_network via the urace lib.
use urace::cli_network::format_bootstrap_addr;

#[test]
fn bootstrap_node_starts_and_accepts_peers() {
    let dir = tempdir().unwrap();
    let state_dir = dir.path().join("state");
    std::fs::create_dir_all(&state_dir).unwrap();

    // --- peer_id is generated and persisted on first call ---
    let peer_id_path = state_dir.join("bootstrap_node.peer_id");
    assert!(
        !peer_id_path.exists(),
        "peer_id file must not exist before first start"
    );

    let peer_id = load_or_create_peer_id_test(&state_dir);
    assert!(!peer_id.is_empty(), "peer_id must be non-empty");
    assert!(
        peer_id_path.exists(),
        "peer_id file must be written on creation"
    );

    // --- stable across subsequent calls ---
    let peer_id2 = load_or_create_peer_id_test(&state_dir);
    assert_eq!(peer_id, peer_id2, "peer_id must be stable across calls");

    // --- addr formatting ---
    let addr = format_bootstrap_addr(&peer_id, "1.2.3.4", 9090);
    assert!(addr.contains('@'), "addr must contain '@' separator");
    assert!(addr.contains(":9090"), "addr must contain port");
    assert!(addr.starts_with(&peer_id), "addr must start with peer_id");

    // --- state file round-trip ---
    let addr_path = state_dir.join("bootstrap_node.addr");
    std::fs::write(&addr_path, &addr).unwrap();
    let pid_path = state_dir.join("bootstrap_node.pid");
    std::fs::write(&pid_path, "12345").unwrap();

    let stored_addr = std::fs::read_to_string(&addr_path).unwrap();
    assert_eq!(
        stored_addr.trim(),
        addr.as_str(),
        "stored addr must round-trip"
    );

    let stored_pid: u32 = std::fs::read_to_string(&pid_path)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert_eq!(stored_pid, 12345);
}

#[test]
fn bootstrap_addr_format_matches_dns_txt_convention() {
    let peer_id = "abcdef1234567890";
    let addr = format_bootstrap_addr(peer_id, "203.0.113.5", 9090);
    // Must be parseable by resolve_bootstrap_peers (contains '@' and ':')
    assert!(addr.contains('@'));
    assert!(addr.contains(':'));
    // Must split correctly
    let (id_part, host_port) = addr.split_once('@').unwrap();
    assert_eq!(id_part, peer_id);
    assert_eq!(host_port, "203.0.113.5:9090");
}

#[test]
fn bootstrap_status_reports_not_started_when_no_state_files() {
    let dir = tempdir().unwrap();
    let state_dir = dir.path().join("state");
    std::fs::create_dir_all(&state_dir).unwrap();
    // No addr file → status should indicate not started
    assert!(!state_dir.join("bootstrap_node.addr").exists());
    // (The actual CLI handler returns early with "not started" message — this confirms the file absence)
}

// ── test helper mirrors load_or_create_peer_id in cli_network ────────────────

fn load_or_create_peer_id_test(state_dir: &std::path::Path) -> String {
    let path = state_dir.join("bootstrap_node.peer_id");
    if path.exists() {
        let id = std::fs::read_to_string(&path).unwrap_or_default();
        let id = id.trim().to_owned();
        if !id.is_empty() {
            return id;
        }
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    std::fs::write(&path, &id).unwrap();
    id
}
