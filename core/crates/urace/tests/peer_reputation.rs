/// Sprint 86 — peer reputation is recorded after a borrow outcome.
/// Tests the ImprovementLoop API used in work_dispatch.

use urace_p2p::peer_improvement::{ImprovementLoop, PeerImprovementRecord};

fn make_record(peer_id: &str, task_id: &str, score: f64) -> PeerImprovementRecord {
    PeerImprovementRecord {
        peer_id: peer_id.to_owned(),
        task_id: task_id.to_owned(),
        quality_score: score,
        at: "2026-12-06T00:00:00Z".to_owned(),
        evidence: Some("output-stub".to_owned()),
    }
}

#[test]
fn peer_reputation_recorded_after_borrow() {
    let mut lp = ImprovementLoop::new();

    lp.record(make_record("peer-b", "task-1", 0.85)).unwrap();

    let score = lp.peer_quality_score("peer-b");
    assert!(
        (score - 0.85).abs() < 1e-9,
        "quality score must equal the recorded value: got {score}"
    );
}

#[test]
fn peer_reputation_averages_multiple_borrows() {
    let mut lp = ImprovementLoop::new();

    lp.record(make_record("peer-b", "task-1", 0.6)).unwrap();
    lp.record(make_record("peer-b", "task-2", 0.8)).unwrap();

    let score = lp.peer_quality_score("peer-b");
    let expected = (0.6 + 0.8) / 2.0;
    assert!(
        (score - expected).abs() < 1e-9,
        "quality score must be the average: expected {expected}, got {score}"
    );
}
