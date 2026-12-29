//! Real P2P savings benchmark — proves empirical cost savings via real UDP routing.
//!
//! Run with:
//!   cargo test -p urace-benchmarking --features real_p2p_test -- real_p2p_savings
//!
//! What this proves: when a P2P peer B responds to bid requests at 50% of local cost,
//! the savings tracker records ≥ 30% savings across tasks routed through it.

#[cfg(feature = "real_p2p_test")]
mod real_p2p_savings {
    use std::sync::Arc;
    use tokio::sync::RwLock;
    use urace_benchmarking::cost_savings::MIN_BORROW_SAVINGS_PCT;
    use urace_cost::{CostLedger, P2pBorrowParams};
    use urace_p2p::{
        p2p_service::{P2PService, P2PServiceConfig},
        KademliaTable, NodeInfo, PeerTaskRouter, RoutingDecision, MIN_COLLATERAL_UCR,
    };

    /// Spin up two real UDP nodes; route 5 tasks through them; assert ≥30% savings.
    #[tokio::test]
    async fn real_p2p_savings_via_udp() {
        // Start B — it will respond to all bid requests with a low bid (0.0001 USD).
        let cfg_b = P2PServiceConfig {
            port: 0,
            bootstrap_peers: vec![],
            peer_id: "bbbb-savings-test".to_string(),
            ..Default::default()
        };
        let mut svc_b = P2PService::new(cfg_b);
        svc_b.start_async().await.expect("B start_async");
        let port_b = svc_b.transport.as_ref().unwrap().local_addr().port();
        let addr_b = format!("127.0.0.1:{port_b}");

        // Create A's transport on a random port without starting the full service,
        // to avoid competing receive loops on the same UDP socket.
        let transport_a = Arc::new(
            urace_p2p::UdpTransport::bind("0.0.0.0:0")
                .await
                .expect("A bind"),
        );

        // Build A's async routing table with B pre-populated.
        let local_peer_id = "aaaa-savings-test";
        let async_table = {
            let mut t = KademliaTable::with_min_collateral(local_peer_id, 0);
            t.add(NodeInfo::with_collateral(
                "bbbb-savings-test",
                &addr_b,
                MIN_COLLATERAL_UCR,
            ));
            Arc::new(RwLock::new(t))
        };

        let router = PeerTaskRouter::new(
            Arc::clone(&transport_a),
            Arc::clone(&async_table),
            local_peer_id,
        );

        // Local cost baseline for claude-sonnet-4-5 at 1000 input tokens (~$0.003 direct).
        // B responds with 0.0001 USD (< 10% of direct cost → well above 30% savings).
        let local_cost_usd = 0.003_f64;
        let ledger = CostLedger::new();

        let n_tasks = 5;
        let mut routed = 0u32;

        for i in 0..n_tasks {
            let task_id = format!("savings-task-{i}");
            let decision = router
                .route_with_cost_check(
                    &task_id,
                    "implementation",
                    local_cost_usd,
                    "claude-sonnet-4-5",
                    1000,
                    0,
                )
                .await;

            if let RoutingDecision::Borrow { peer } = decision {
                ledger.record_p2p_routing_decision(P2pBorrowParams {
                    peer_id: peer.peer_id.clone(),
                    task_id: task_id.clone(),
                    session_id: "bench".into(),
                    input_tokens: 1000,
                    duration_ms: 10.0,
                    bid_usd: peer.bid_usd,
                    direct_usd: local_cost_usd,
                    scope: Some("implementation".into()),
                });
                routed += 1;
            }
        }

        assert!(
            routed >= 1,
            "at least 1 task must be routed via P2P (got 0); check B responded to bid requests"
        );

        let total_saving = ledger.p2p_total_saving_usd();
        let total_direct = local_cost_usd * routed as f64;
        let savings_pct = if total_direct > 0.0 {
            total_saving / total_direct * 100.0
        } else {
            0.0
        };

        assert!(
            savings_pct >= MIN_BORROW_SAVINGS_PCT,
            "empirical P2P savings {savings_pct:.1}% < floor {MIN_BORROW_SAVINGS_PCT:.1}%; \
             routed={routed}/{n_tasks}, total_saving_usd={total_saving:.6}"
        );
    }
}

// Always-on smoke test: savings measurement machinery works without network.
#[test]
fn p2p_savings_measurement_smoke() {
    use urace_benchmarking::cost_savings::MIN_BORROW_SAVINGS_PCT;
    use urace_cost::{CostLedger, P2pBorrowParams};

    let ledger = CostLedger::new();
    let local_cost = 0.01_f64;
    // Bid at 1% of local cost — matches BORROW_COST_CEILING_FRACTION → 99% savings.
    let bid_usd = local_cost * 0.01;

    for i in 0..10 {
        ledger.record_p2p_routing_decision(P2pBorrowParams {
            peer_id: "peer-b".into(),
            task_id: format!("task-{i}"),
            session_id: "bench".into(),
            input_tokens: 1000,
            duration_ms: 5.0,
            bid_usd,
            direct_usd: local_cost,
            scope: Some("implementation".into()),
        });
    }

    let routed = ledger
        .p2p_tasks_routed
        .load(std::sync::atomic::Ordering::Relaxed);
    assert_eq!(routed, 10, "10 tasks must be counted as routed");

    let total_saving = ledger.p2p_total_saving_usd();
    let expected_saving = (local_cost - bid_usd) * 10.0;
    assert!(
        (total_saving - expected_saving).abs() < 1e-9,
        "total_saving {total_saving:.6} != expected {expected_saving:.6}"
    );

    let savings_pct = total_saving / (local_cost * 10.0) * 100.0;
    assert!(
        savings_pct >= MIN_BORROW_SAVINGS_PCT,
        "savings {savings_pct:.1}% < floor {MIN_BORROW_SAVINGS_PCT:.1}%"
    );
}
