//! Status --network peer reputation integration test — Sprint 151.

use urace_ledger::ledger_reputation::ReputationStore;

/// Seeds 3 peers into a reputation ledger and verifies top_n_peers returns them
/// ordered by score, as the `urace status --network` output path would render.
#[test]
fn status_network_shows_peer_reputation() {
    let dir = tempfile::tempdir().unwrap();
    let rep_path = dir.path().join("reputation.jsonl");
    let hmac_key = [42u8; 32];
    let store = ReputationStore::open(&rep_path, hmac_key).unwrap();

    // Seed 3 peers with known scores.
    store
        .update_reputation_from_outcome("peer-alpha", true, 2.5)
        .unwrap();
    store
        .update_reputation_from_outcome("peer-alpha", true, 1.0)
        .unwrap();
    store
        .update_reputation_from_outcome("peer-beta", true, 1.5)
        .unwrap();
    store
        .update_reputation_from_outcome("peer-beta", false, 0.3)
        .unwrap();
    store
        .update_reputation_from_outcome("peer-gamma", true, 4.0)
        .unwrap();

    let top = store.top_n_peers(5).unwrap();

    // All three peers must appear.
    let ids: Vec<&str> = top.iter().map(|p| p.peer_id.as_str()).collect();
    assert!(
        ids.contains(&"peer-alpha"),
        "peer-alpha must be in top peers"
    );
    assert!(ids.contains(&"peer-beta"), "peer-beta must be in top peers");
    assert!(
        ids.contains(&"peer-gamma"),
        "peer-gamma must be in top peers"
    );

    // Ordered by score descending: gamma (4.0) > alpha (3.5) > beta (1.2).
    assert_eq!(top[0].peer_id, "peer-gamma");
    assert_eq!(top[1].peer_id, "peer-alpha");
    assert_eq!(top[2].peer_id, "peer-beta");

    // accept/reject counts must reflect the calls.
    let alpha = top.iter().find(|p| p.peer_id == "peer-alpha").unwrap();
    assert_eq!(alpha.accepted, 2);
    assert_eq!(alpha.rejected, 0);

    let beta = top.iter().find(|p| p.peer_id == "peer-beta").unwrap();
    assert_eq!(beta.accepted, 1);
    assert_eq!(beta.rejected, 1);
}
