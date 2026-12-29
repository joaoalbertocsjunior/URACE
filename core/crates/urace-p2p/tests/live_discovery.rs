//! Integration tests for real-UDP DHT peer discovery between two local nodes.

use urace_p2p::kademlia::peer_id_to_node_id;
use urace_p2p::p2p_service::{P2PService, P2PServiceConfig};

/// Two nodes on loopback: Node B bootstraps from Node A's auto-assigned port and
/// must discover Node A in its DHT routing table within 2 seconds.
#[tokio::test]
async fn two_node_loopback_discovery() {
    let cfg_a = P2PServiceConfig {
        port: 0,
        bootstrap_peers: vec![],
        peer_id: "nodeA-disc-test".to_string(),
        advertise: false,
        ..Default::default()
    };
    let mut svc_a = P2PService::new(cfg_a);
    svc_a.start_async().await.unwrap();
    let addr_a = svc_a.transport.as_ref().unwrap().local_addr();

    let cfg_b = P2PServiceConfig {
        port: 0,
        bootstrap_peers: vec![format!("nodeA-disc-test@{addr_a}")],
        peer_id: "nodeB-disc-test".to_string(),
        advertise: false,
        ..Default::default()
    };
    let mut svc_b = P2PService::new(cfg_b);
    svc_b.start_async().await.unwrap();

    let target_a = peer_id_to_node_id("nodeA-disc-test");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let mut found = false;
    while std::time::Instant::now() < deadline {
        if let Some(t) = svc_b.async_routing_table.as_ref() {
            if t.read()
                .await
                .closest(&target_a, 5)
                .iter()
                .any(|n| n.peer_id == "nodeA-disc-test")
            {
                found = true;
                break;
            }
        }
        tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;
    }
    assert!(
        found,
        "Node B should discover Node A via DHT bootstrap within 2s"
    );
}

/// Connects to a real external peer when `URACE_LIVE_PEER` is set.
/// Format: `peer_id@host:port`
#[ignore]
#[tokio::test]
async fn two_node_live_external() {
    let live_peer = std::env::var("URACE_LIVE_PEER")
        .expect("set URACE_LIVE_PEER=peer_id@host:port to run this test");
    let cfg = P2PServiceConfig {
        port: 0,
        bootstrap_peers: vec![live_peer],
        peer_id: "local-live-test".to_string(),
        advertise: false,
        ..Default::default()
    };
    let mut svc = P2PService::new(cfg);
    svc.start_async().await.unwrap();

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut found = false;
    while std::time::Instant::now() < deadline {
        if let Some(t) = svc.async_routing_table.as_ref() {
            if !t.read().await.closest(&[0u8; 32], 1).is_empty() {
                found = true;
                break;
            }
        }
        tokio::time::sleep(tokio::time::Duration::from_millis(200)).await;
    }
    assert!(
        found,
        "Should discover at least one peer from the live bootstrap node within 5s"
    );
}
