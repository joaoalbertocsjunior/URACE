//! Unit tests: market clearing price — competitive bid selection with epsilon rule.
//!
//! Tests call `market_clear` directly with synthetic bids; no UDP required.

use urace_p2p::peer_task_router::{market_clear, RoutingDecision, TaskBid};

fn bid(peer_id: &str, bid_usd: f64) -> TaskBid {
    TaskBid {
        peer_id: peer_id.to_string(),
        peer_addr: format!("127.0.0.1:400{}", peer_id.len()),
        task_id: "task-mc-1".to_string(),
        bid_usd,
        capability_attestation: "subprocess".to_string(),
        transaction_id: "txid-mc".to_string(),
    }
}

#[test]
fn market_clearing_selects_cheapest() {
    // 3 competing peers: direct cost = 0.01
    // peer-A = 0.009, peer-B = 0.007, peer-C = 0.008
    // Epsilon threshold = 0.01 * 0.99 = 0.0099 — all three qualify
    // Winner must be peer-B (cheapest)
    let bids = vec![
        bid("peer-A", 0.009),
        bid("peer-B", 0.007),
        bid("peer-C", 0.008),
    ];
    let decision = market_clear(bids, 0.01, "local-node");
    match decision {
        RoutingDecision::Borrow { peer } => {
            assert_eq!(peer.peer_id, "peer-B", "cheapest peer must win");
            assert!((peer.bid_usd - 0.007).abs() < 1e-9);
        }
        RoutingDecision::ExecuteLocally => panic!("expected Borrow but got ExecuteLocally"),
    }
}

#[test]
fn market_clearing_fallback_local() {
    // All bids at or above direct cost — none qualify under the 1% epsilon rule.
    // direct = 0.01, epsilon threshold = 0.0099
    // peer-X = 0.01 (equal — does not qualify)
    // peer-Y = 0.0099 (at threshold — does not qualify: must be strictly less than)
    // peer-Z = 0.011 (above — does not qualify)
    let bids = vec![
        bid("peer-X", 0.01),
        bid("peer-Y", 0.0099),
        bid("peer-Z", 0.011),
    ];
    let decision = market_clear(bids, 0.01, "local-node");
    assert_eq!(
        decision,
        RoutingDecision::ExecuteLocally,
        "no bid qualifies — must fall back to local execution"
    );
}

#[test]
fn market_clearing_excludes_self() {
    // A self-bid must never win even if it is the cheapest.
    let bids = vec![
        bid("local-node", 0.001),
        bid("remote-peer", 0.005),
    ];
    let decision = market_clear(bids, 0.01, "local-node");
    match decision {
        RoutingDecision::Borrow { peer } => {
            assert_eq!(peer.peer_id, "remote-peer");
        }
        RoutingDecision::ExecuteLocally => panic!("remote-peer qualifies but got ExecuteLocally"),
    }
}
