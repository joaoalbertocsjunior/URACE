//! Integration test: `KademliaTable::closest_with_capability` filters by peer capability.

use urace_p2p::kademlia::{peer_id_to_node_id, KademliaTable, NodeInfo};
use urace_p2p::p2p_capabilities::PeerCapabilities;

#[test]
fn capability_filter_excludes_non_executor() {
    let local_id = "local-filter-test";
    let mut table = KademliaTable::with_min_collateral(local_id, 0);

    // A: executor=true
    let mut a = NodeInfo::with_collateral("peer-a-exec", "127.0.0.1:4100", 0);
    a.capabilities = Some(PeerCapabilities {
        executor: true,
        ..Default::default()
    });

    // B: executor=false
    let mut b = NodeInfo::with_collateral("peer-b-no-exec", "127.0.0.1:4101", 0);
    b.capabilities = Some(PeerCapabilities {
        executor: false,
        ..Default::default()
    });

    // C: executor=true
    let mut c = NodeInfo::with_collateral("peer-c-exec", "127.0.0.1:4102", 0);
    c.capabilities = Some(PeerCapabilities {
        executor: true,
        ..Default::default()
    });

    table.add(a);
    table.add(b);
    table.add(c);

    let target = peer_id_to_node_id(local_id);
    let results = table.closest_with_capability(&target, 10, |caps| caps.executor);

    let ids: Vec<&str> = results.iter().map(|n| n.peer_id.as_str()).collect();
    assert!(
        ids.contains(&"peer-a-exec"),
        "A (executor) must be included"
    );
    assert!(
        ids.contains(&"peer-c-exec"),
        "C (executor) must be included"
    );
    assert!(
        !ids.contains(&"peer-b-no-exec"),
        "B (non-executor) must be excluded"
    );
    assert_eq!(results.len(), 2, "exactly two executor peers");
}

#[test]
fn capability_filter_includes_unknown_caps() {
    // Nodes without capabilities set (None) must be included for backwards compat.
    let local_id = "local-compat-test";
    let mut table = KademliaTable::with_min_collateral(local_id, 0);

    // No capabilities set → treated as capable.
    table.add(NodeInfo::with_collateral(
        "peer-unknown-caps",
        "127.0.0.1:4200",
        0,
    ));

    let target = peer_id_to_node_id(local_id);
    let results = table.closest_with_capability(&target, 10, |caps| caps.executor);
    assert_eq!(results.len(), 1, "unknown-caps node must be included");
}
