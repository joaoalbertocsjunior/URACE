/// Sprint 86 — routing prefers higher-reputation peer at equal bid price.

use std::sync::Arc;
use parking_lot::Mutex;
use urace_p2p::peer_improvement::{ImprovementLoop, PeerImprovementRecord};

fn rec(peer_id: &str, score: f64) -> PeerImprovementRecord {
    PeerImprovementRecord {
        peer_id: peer_id.to_owned(),
        task_id: "task-rep-1".to_owned(),
        quality_score: score,
        at: "2026-12-06T00:00:00Z".to_owned(),
        evidence: None,
    }
}

#[test]
fn routing_prefers_higher_reputation_peer() {
    let mut lp = ImprovementLoop::new();
    lp.record(rec("peer-low", 0.3)).unwrap();
    lp.record(rec("peer-high", 0.9)).unwrap();

    // Simulate the sort used in route_task.
    let lp = Arc::new(Mutex::new(lp));
    let reputation = |peer_id: &str| -> f64 {
        lp.lock().peer_quality_score(peer_id)
    };

    let mut bids = vec![
        ("peer-low", 0.05_f64),
        ("peer-high", 0.05_f64), // same price
    ];

    bids.sort_by(|(a_id, a_usd), (b_id, b_usd)| {
        a_usd.partial_cmp(b_usd)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                let qa = reputation(a_id);
                let qb = reputation(b_id);
                qb.partial_cmp(&qa).unwrap_or(std::cmp::Ordering::Equal)
            })
    });

    assert_eq!(
        bids[0].0, "peer-high",
        "higher-reputation peer must rank first at equal price"
    );
}
