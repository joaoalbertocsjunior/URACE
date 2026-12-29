//! Integration test: gossip AssetAnnouncement — A gossips a capability, B caches it.
//!
//! Flow:
//! 1. Node B starts with `start_async` (receives inbound messages).
//! 2. Node A starts with an asset-announcement channel, bootstrapped to B.
//! 3. The test sends an `AssetAnnouncementMsg` into A's channel.
//! 4. A's gossip task broadcasts `KademliaMessage::AssetAnnouncement` to B.
//! 5. B's inbound handler inserts the entry into `remote_asset_cache`.
//! 6. Assert B's cache contains the announced capability.

#![cfg(feature = "full_p2p_test")]

use std::sync::Arc;
use urace_p2p::p2p_service::{AssetAnnouncementMsg, P2PService, P2PServiceConfig};
use urace_p2p::test_helpers::wait_for_peer_count;

#[tokio::test]
async fn gossip_asset_announcement() {
    // ── Node B: receives gossip ───────────────────────────────────────────────
    let b_peer_id = "b-gossip-00000000000000000000000000000000000000000000000000000001";
    let mut b_svc = P2PService::new(P2PServiceConfig {
        port: 0,
        bootstrap_peers: vec![],
        relay_only: false,
        peer_id: b_peer_id.to_string(),
        max_peers: 10,
        ..Default::default()
    });
    b_svc.start_async().await.expect("B start_async failed");
    let b_port = b_svc.transport.as_ref().unwrap().local_addr().port();
    let b_addr = format!("127.0.0.1:{b_port}");
    let b_cache = Arc::clone(&b_svc.remote_asset_cache);

    // ── Node A: gossips asset, bootstrapped to B ──────────────────────────────
    let a_peer_id = "a-gossip-00000000000000000000000000000000000000000000000000000002";
    let (tx, rx) = tokio::sync::mpsc::channel::<AssetAnnouncementMsg>(8);
    let mut a_svc = P2PService::new(P2PServiceConfig {
        port: 0,
        bootstrap_peers: vec![format!("{b_peer_id}@{b_addr}")],
        relay_only: false,
        peer_id: a_peer_id.to_string(),
        max_peers: 10,
        ..Default::default()
    })
    .with_asset_announcer(rx);
    a_svc.start_async().await.expect("A start_async failed");

    // Wait for A's routing table to include B (from bootstrap ping reply).
    wait_for_peer_count(&a_svc, 1, 5)
        .await
        .expect("A must discover B within 5s");

    // ── Send announcement from A ──────────────────────────────────────────────
    tx.send(AssetAnnouncementMsg {
        feature_id: "feat-ml-001".to_string(),
        capability_tag: "ml_inference".to_string(),
        owner_peer_id: a_peer_id.to_string(),
        shard_commitments: vec![],
        transitive_dep_count: 0,
    })
    .await
    .expect("send must succeed");

    // Allow gossip task to broadcast and B to process.
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;

    // ── Assert B cached the announcement ─────────────────────────────────────
    let cached = b_cache.get("ml_inference");
    assert!(
        cached.is_some(),
        "B's remote_asset_cache must contain 'ml_inference' after gossip"
    );
    let (feature_id, owner) = cached.unwrap().clone();
    assert_eq!(feature_id, "feat-ml-001");
    assert_eq!(owner, a_peer_id);
}
