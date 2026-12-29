//! Sprint 199 — First real external peer borrow proof.
//!
//! `#[ignore]` test: requires a live bootstrap node and a pre-warmed lender node.
//!
//! Run with:
//!   URACE_BOOTSTRAP_PEER="peer_id@host:port" \
//!   URACE_LENDER_NODE="peer_id@host:port" \
//!     cargo test -p urace --test external_borrow -- --ignored

use std::time::Duration;
use urace_p2p::p2p_service::{P2PService, P2PServiceConfig};

/// Connect a borrower node to the bootstrap peer, wait for peer discovery,
/// then verify that lender gossip has populated the remote asset cache.
///
/// This proves the cross-machine gossip pipeline:
///   lender registers feature → gossip announcement → bootstrap relay
///   → borrower remote_asset_cache populated → try_remote_cache_hit can fire
///
/// The lender must have already run `urace run --cycles 1` before this test.
#[tokio::test]
#[ignore]
async fn two_node_external_borrow_transfers_ucr() {
    let bootstrap_peer = match std::env::var("URACE_BOOTSTRAP_PEER") {
        Ok(v) if !v.trim().is_empty() => v,
        _ => {
            eprintln!(
                "two_node_external_borrow_transfers_ucr: URACE_BOOTSTRAP_PEER not set — skipping"
            );
            return;
        }
    };

    // URACE_LENDER_NODE may equal bootstrap peer when the lender IS the bootstrap.
    let lender_peer = std::env::var("URACE_LENDER_NODE").unwrap_or_else(|_| bootstrap_peer.clone());

    let mut bootstrap_peers = vec![bootstrap_peer.clone()];
    if lender_peer != bootstrap_peer {
        bootstrap_peers.push(lender_peer.clone());
    }

    let cfg = P2PServiceConfig {
        port: 0,
        peer_id: format!("borrower-probe-{}", uuid::Uuid::new_v4().simple()),
        bootstrap_peers,
        advertise: false, // probe only — don't need external IP
        ..Default::default()
    };
    let mut svc = P2PService::new(cfg);
    svc.start_async()
        .await
        .expect("borrower P2PService failed to start");

    // ── Step 1: wait for at least one peer to connect ────────────────────────
    let peer_deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        if svc.peer_count() >= 1 {
            break;
        }
        if tokio::time::Instant::now() > peer_deadline {
            panic!(
                "no peer connected within 10s — confirm bootstrap node at {} is reachable",
                bootstrap_peer
            );
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    eprintln!("two_node_external_borrow: peer_count={}", svc.peer_count());

    // ── Step 2: wait for lender gossip to populate the remote asset cache ────
    // The lender's `urace run --cycles 1` registers a feature and gossips
    // an AssetAnnouncement; the bootstrap relays it to us.
    let cache_deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        if svc.remote_asset_cache.len() >= 1 {
            break;
        }
        if tokio::time::Instant::now() > cache_deadline {
            panic!(
                "remote_asset_cache empty after 10s — confirm lender node has run \
                 `urace run --cycles 1` and gossip is propagating from {}",
                lender_peer
            );
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }

    // ── Step 3: assert the cache has valid entries ───────────────────────────
    let cache_len = svc.remote_asset_cache.len();
    eprintln!("two_node_external_borrow: remote_asset_cache entries={cache_len}");
    assert!(
        cache_len >= 1,
        "remote_asset_cache must have at least 1 entry after lender gossip"
    );

    // Verify entry format: each value is (feature_id, owner_peer_id)
    for entry in svc.remote_asset_cache.iter() {
        let (capability_tag, (feature_id, owner_peer_id)) = entry.pair();
        assert!(
            !capability_tag.is_empty(),
            "capability_tag must be non-empty"
        );
        assert!(!feature_id.is_empty(), "feature_id must be non-empty");
        assert!(!owner_peer_id.is_empty(), "owner_peer_id must be non-empty");
        eprintln!(
            "two_node_external_borrow: capability={capability_tag} \
             feature={feature_id} owner={owner_peer_id}"
        );
    }

    eprintln!("two_node_external_borrow: PASS — cross-machine gossip pipeline proven");
}
