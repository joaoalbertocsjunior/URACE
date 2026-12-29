//! Sprint 47 — Cross-process P2P integration test.
//!
//! Two nodes discover each other via UDP, Node A routes a task to Node B, and
//! both ledger sides (debit on A, credit on B) settle correctly.

use std::time::Duration;
use urace_ledger::credit_ledger::{CreditLedger, UNIT};
use urace_p2p::p2p_service::{P2PService, P2PServiceConfig};
use urace_p2p::peer_task_router::RoutingDecision;

#[tokio::test]
async fn two_nodes_route_and_settle() {
    // ── Node A — no bootstrap peers ──────────────────────────────────────────
    let cfg_a = P2PServiceConfig {
        port: 0,
        peer_id: "nodeaaaa".to_string(),
        bootstrap_peers: vec![],
        ..Default::default()
    };
    let mut svc_a = P2PService::new(cfg_a);
    svc_a.start_async().await.unwrap();
    let port_a = svc_a.transport.as_ref().unwrap().local_addr().port();

    // ── Node B — bootstraps to A ─────────────────────────────────────────────
    let cfg_b = P2PServiceConfig {
        port: 0,
        peer_id: "nodedddd".to_string(),
        bootstrap_peers: vec![format!("nodeaaaa@127.0.0.1:{port_a}")],
        ..Default::default()
    };
    let mut svc_b = P2PService::new(cfg_b);
    svc_b.start_async().await.unwrap();

    // Allow bootstrap ping + bid-request round-trip to complete.
    tokio::time::sleep(Duration::from_millis(300)).await;

    // ── A routes a task; B's bid responder should reply ──────────────────────
    let router_a = svc_a
        .task_router
        .as_ref()
        .expect("task_router not set after start_async");
    let decision = router_a
        .route_with_cost_check(
            "task-p47-001",
            "inference",
            0.01, // local_cost_usd — B's bid (0.0001) must beat this
            "gpt-4",
            1_000,
            500,
        )
        .await;

    // ── Assert routing decided to borrow from B ──────────────────────────────
    let peer_bid = match decision {
        RoutingDecision::Borrow { peer } => peer,
        RoutingDecision::ExecuteLocally => {
            panic!(
                "expected RoutingDecision::Borrow but got ExecuteLocally — \
                    bid responder may not have replied in time"
            );
        }
    };
    assert_eq!(
        peer_bid.peer_id, "nodedddd",
        "winning bid should come from Node B"
    );
    assert!(
        peer_bid.bid_usd < 0.01,
        "bid must be cheaper than local cost"
    );

    // ── Ledger settlement — debit A, credit B ────────────────────────────────
    let dir = tempfile::tempdir().unwrap();
    let hmac_key = [7u8; 32];

    let ledger_a = CreditLedger::open(dir.path().join("ledger_a.jsonl"), hmac_key).unwrap();
    let ledger_b = CreditLedger::open(dir.path().join("ledger_b.jsonl"), hmac_key).unwrap();

    // Seed A with 1 UNIT so it can pay.
    ledger_a.credit("nodeaaaa", UNIT, "seed", None).unwrap();

    // Convert USD bid to UCR (1 UCR ≈ $0.000_001 → bid_usd × UNIT).
    // Floor at 1 to avoid NonPositiveAmount.
    let bid_ucr = ((peer_bid.bid_usd * UNIT as f64) as i64).max(1);

    ledger_a
        .debit("nodeaaaa", bid_ucr, "p2p_borrow", Some(&peer_bid.task_id))
        .unwrap();
    ledger_b
        .credit("nodedddd", bid_ucr, "p2p_earn", Some(&peer_bid.task_id))
        .unwrap();

    let bal_a = ledger_a.balance("nodeaaaa").unwrap();
    let bal_b = ledger_b.balance("nodedddd").unwrap();

    assert!(bal_a < UNIT, "A must have spent some UCR");
    assert!(bal_a > 0, "A should still have a positive balance");
    assert_eq!(bal_b, bid_ucr, "B's credit must equal the bid amount");
}
