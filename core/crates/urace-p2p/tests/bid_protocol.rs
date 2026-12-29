//! Integration test: real UDP TaskBidRequest → TaskBidResponse exchange.
//!
//! Node A sends a TaskBidRequest to Node B via real UDP sockets.
//! Node B (full P2PService with inbound handler) replies with a TaskBidResponse.
//! Node A's router collects the response and returns a Borrow routing decision.

use std::sync::Arc;
use tokio::sync::RwLock;
use urace_p2p::kademlia::{KademliaTable, NodeInfo};
use urace_p2p::p2p_service::{P2PService, P2PServiceConfig};
use urace_p2p::peer_task_router::{PeerTaskRouter, RoutingDecision};
use urace_p2p::transport::UdpTransport;

#[tokio::test]
async fn bid_protocol_real_udp() {
    // — Node B: full service so its inbound handler can respond to TaskBidRequest —
    let b_peer_id = "b-peer-0000000000000000000000000000000000000000000000000000000000000001";
    let mut b_service = P2PService::new(P2PServiceConfig {
        port: 0, // OS assigns random port
        bootstrap_peers: vec![],
        relay_only: false,
        peer_id: b_peer_id.to_string(),
        max_peers: 10,
        ..Default::default()
    });
    b_service.start_async().await.expect("B start_async failed");

    // Determine B's real listening port (bound on 0.0.0.0:PORT → use 127.0.0.1:PORT).
    let b_port = b_service
        .transport
        .as_ref()
        .expect("B must have transport after start_async")
        .local_addr()
        .port();
    let b_addr = format!("127.0.0.1:{b_port}");

    // — Node A: manual transport + routing table with B — no service receive loop —
    // Not calling start_async on A means only A's router reads from A's socket,
    // so the TaskBidResponse from B is reliably delivered to the router.
    let a_peer_id = "a-peer-0000000000000000000000000000000000000000000000000000000000000002";
    let a_transport = Arc::new(
        UdpTransport::bind("127.0.0.1:0")
            .await
            .expect("A transport bind failed"),
    );

    // Build A's routing table with B pre-seeded (min_collateral=0 for test).
    let a_table = {
        let mut t = KademliaTable::with_min_collateral(a_peer_id, 0);
        t.add(NodeInfo::with_collateral(b_peer_id, &b_addr, 0));
        Arc::new(RwLock::new(t))
    };

    let a_router = Arc::new(PeerTaskRouter::new(
        Arc::clone(&a_transport),
        Arc::clone(&a_table),
        a_peer_id,
    ));

    // Brief pause so B's receive loop is ready to accept messages.
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;

    // A routes the task — should get a Borrow decision with B's bid.
    let decision = a_router
        .route_with_cost_check(
            "task-smoke-1",
            "planning",
            0.01,
            "claude-sonnet-4-6",
            1000,
            0,
        )
        .await;

    match decision {
        RoutingDecision::Borrow { ref peer } => {
            assert_eq!(peer.peer_id, b_peer_id, "winning bid must come from B");
            assert!(
                peer.bid_usd < 0.01,
                "B's bid must be cheaper than the direct cost 0.01, got {}",
                peer.bid_usd
            );
        }
        RoutingDecision::ExecuteLocally => {
            panic!("expected Borrow from B but got ExecuteLocally — B did not respond in time");
        }
    }
}
