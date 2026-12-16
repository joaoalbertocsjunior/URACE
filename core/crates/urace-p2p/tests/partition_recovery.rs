//! Sprint 163 — Network partition recovery and gossip state reconciliation.
//!
//! Three-node test: A gossips a feature to B. C starts late (missed gossip —
//! simulates partition). After C reconnects (bootstraps to A), A re-announces
//! via `reannounce_to_peer()`. Asserts:
//!   1. B caches the feature from the initial announcement.
//!   2. C caches the feature after the re-announcement.
//!   3. No duplicate entries — the cache stores exactly one entry per capability
//!      even when the same announcement arrives twice (double-mint guard).

#![cfg(feature = "full_p2p_test")]

use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use urace_p2p::p2p_service::{AssetAnnouncementMsg, P2PService, P2PServiceConfig};

/// Build a named node with no bootstraps and an optional asset-announcer channel.
async fn start_node(
    peer_id: &str,
    bootstrap_peers: Vec<String>,
    announce_rx: Option<mpsc::Receiver<AssetAnnouncementMsg>>,
) -> P2PService {
    let mut svc = P2PService::new(P2PServiceConfig {
        port: 0,
        bootstrap_peers,
        relay_only: false,
        peer_id: peer_id.to_string(),
        max_peers: 10,
        ..Default::default()
    });
    if let Some(rx) = announce_rx {
        svc = svc.with_asset_announcer(rx);
    }
    svc.start_async().await.expect("start_async must succeed");
    svc
}

/// Poll `cache.contains_key(key)` until true or deadline.
async fn wait_for_cache_key(
    cache: &Arc<dashmap::DashMap<String, (String, String)>>,
    key: &str,
    timeout: Duration,
) -> bool {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if cache.contains_key(key) {
            return true;
        }
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn partition_then_reconnect_populates_remote_cache() {
    // ── Node B: will receive the initial gossip ───────────────────────────────
    let b_id = "b-part-00000000000000000000000000000000000000000000000000000001";
    let node_b = start_node(b_id, vec![], None).await;
    let b_port = node_b.transport.as_ref().unwrap().local_addr().port();
    let b_addr = format!("127.0.0.1:{b_port}");
    let b_cache = Arc::clone(&node_b.remote_asset_cache);

    // ── Node A: gossiper, bootstrapped to B ───────────────────────────────────
    let a_id = "a-part-00000000000000000000000000000000000000000000000000000002";
    let (tx_a, rx_a) = mpsc::channel::<AssetAnnouncementMsg>(8);
    let node_a = start_node(a_id, vec![format!("{b_id}@{b_addr}")], Some(rx_a)).await;
    let a_port = node_a.transport.as_ref().unwrap().local_addr().port();
    let a_addr = format!("127.0.0.1:{a_port}");

    // Allow A's bootstrap ping → B pong to settle (A populates routing table with B).
    tokio::time::sleep(Duration::from_millis(200)).await;

    // ── A announces a feature; B should cache it ─────────────────────────────
    tx_a.send(AssetAnnouncementMsg {
        feature_id: "feat-partition-001".to_string(),
        capability_tag: "code_generation".to_string(),
        owner_peer_id: a_id.to_string(),
        shard_commitments: vec![],
        transitive_dep_count: 0,
    })
    .await
    .expect("send announcement");

    // Allow gossip broadcast to reach B.
    let b_got_it = wait_for_cache_key(&b_cache, "code_generation", Duration::from_secs(3)).await;
    assert!(
        b_got_it,
        "Node B must cache 'code_generation' from A's initial announcement"
    );

    // ── Node C: late joiner — simulates a partitioned node reconnecting ───────
    // C starts AFTER A's initial announcement. It missed the gossip.
    let c_id = "c-part-00000000000000000000000000000000000000000000000000000003";
    let node_c = start_node(c_id, vec![format!("{a_id}@{a_addr}")], None).await;
    let c_cache = Arc::clone(&node_c.remote_asset_cache);

    // Allow C's bootstrap ping → A pong; A adds C to its routing table.
    tokio::time::sleep(Duration::from_millis(200)).await;

    // C missed the gossip — it must NOT have the entry yet.
    assert!(
        !c_cache.contains_key("code_generation"),
        "Node C must NOT have cached 'code_generation' before re-announcement"
    );

    // ── Re-announcement on reconnect ─────────────────────────────────────────
    // A re-announces to C using `reannounce_to_peer` — the DHT-store-backed path
    // that the runtime loop would call on peer-reconnect events.
    let c_port = node_c.transport.as_ref().unwrap().local_addr().port();
    let c_addr = format!("127.0.0.1:{c_port}");
    node_a.reannounce_to_peer(&c_addr).await;

    // Allow the directed re-announcement to reach C.
    let c_got_it = wait_for_cache_key(&c_cache, "code_generation", Duration::from_secs(3)).await;
    assert!(
        c_got_it,
        "Node C must cache 'code_generation' after re-announcement from A on reconnect"
    );

    // ── Re-announcement must not double-mint ─────────────────────────────────
    // B already had the entry from the first broadcast.
    // A re-announces via channel (all-peers broadcast) — B receives it again.
    // The DashMap overwrites on duplicate key — cache size must stay at 1.
    tx_a.send(AssetAnnouncementMsg {
        feature_id: "feat-partition-001".to_string(),
        capability_tag: "code_generation".to_string(),
        owner_peer_id: a_id.to_string(),
        shard_commitments: vec![],
        transitive_dep_count: 0,
    })
    .await
    .expect("re-send announcement");

    tokio::time::sleep(Duration::from_millis(150)).await;

    assert_eq!(
        b_cache.len(),
        1,
        "B's remote_asset_cache must hold exactly 1 entry after duplicate announcement (no double-mint)"
    );
    assert_eq!(
        c_cache.len(),
        1,
        "C's remote_asset_cache must hold exactly 1 entry after duplicate announcement (no double-mint)"
    );

    // Final state check.
    let (feat_b, _) = b_cache.get("code_generation").unwrap().clone();
    let (feat_c, _) = c_cache.get("code_generation").unwrap().clone();
    assert_eq!(feat_b, "feat-partition-001");
    assert_eq!(feat_c, "feat-partition-001");
}
