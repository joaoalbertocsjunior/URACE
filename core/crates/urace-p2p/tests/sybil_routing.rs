/// Sprint 85 — sybil collateral enforcement at routing time.
///
/// Zero-collateral peers must be excluded from the candidate list before
/// bid requests are broadcast. With all candidates filtered out, route_task
/// returns a self-bid immediately (no network round-trip / timeout).
use std::sync::Arc;
use tokio::sync::RwLock;
use urace_p2p::kademlia::{KademliaTable, NodeInfo, MIN_COLLATERAL_UCR};
use urace_p2p::peer_task_router::PeerTaskRouter;
use urace_p2p::sybil_registry::{CollateralRecord, SybilRegistry};
use urace_p2p::transport::UdpTransport;

fn collateral_record(peer_id: &str, ucr: u128) -> CollateralRecord {
    CollateralRecord {
        peer_id: peer_id.to_owned(),
        collateral_ucr: ucr,
        registered_at: 0,
        subnet: None,
        master_pubkey: None,
    }
}

/// Zero-collateral peer is excluded — route_task falls back to self-bid immediately.
#[tokio::test]
async fn sybil_routing_excludes_zero_collateral() {
    let transport = Arc::new(UdpTransport::bind("127.0.0.1:0").await.unwrap());
    let table = Arc::new(RwLock::new(KademliaTable::new("router-sybil")));

    // peer-B in routing table but NOT in sybil_registry (collateral = 0).
    {
        let mut t = table.write().await;
        t.add(NodeInfo::with_collateral(
            "peer-b-zero-collateral",
            "127.0.0.1:19997",
            MIN_COLLATERAL_UCR, // routing table admission passes; sybil filter rechecks
        ));
    }

    // Sybil registry has peer-A (sufficient collateral) but NOT peer-B.
    let mut registry = SybilRegistry::new(MIN_COLLATERAL_UCR as u128);
    registry
        .register(collateral_record(
            "peer-a-sufficient",
            MIN_COLLATERAL_UCR as u128,
        ))
        .unwrap();

    let router = PeerTaskRouter::new(transport, table, "router-sybil")
        .with_sybil_registry(Arc::new(registry));

    // peer-B not in sybil_registry → collateral_for returns 0 → filtered out → self-bid.
    let bid = router
        .route_task("task-sybil-test", "build", 100, 0.05)
        .await;

    assert_eq!(
        bid.peer_id, "router-sybil",
        "zero-collateral peer must be excluded; router falls back to self-bid"
    );
}

/// Peer with sufficient collateral is not filtered (collateral_for returns >= MIN).
#[test]
fn sybil_registry_collateral_for_returns_correct_value() {
    let mut registry = SybilRegistry::new(MIN_COLLATERAL_UCR as u128);

    registry
        .register(collateral_record("peer-a", MIN_COLLATERAL_UCR as u128))
        .unwrap();

    assert_eq!(
        registry.collateral_for("peer-a"),
        MIN_COLLATERAL_UCR as u128
    );
    assert_eq!(
        registry.collateral_for("unknown"),
        0,
        "unknown peer → 0 collateral"
    );
}
