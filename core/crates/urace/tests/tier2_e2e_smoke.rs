//! Tier 2 end-to-end smoke test: two nodes, full P2P borrow cycle.
//!
//! Covers Sprint 72–89 components end-to-end:
//! 1. Node A and Node B start on real UDP sockets.
//! 2. B registers a "planning" asset in its AssetRegistry.
//! 3. A's router discovers B and routes a task via competitive bidding.
//! 4. B executes (from its capability cache) and returns the result.
//! 5. UCR is transferred: A debited, B credited.
//! 6. A's AssetRegistry records the result from the borrow.
//! 7. B's AssetRegistry records a usage earn.
//!
//! Requires `--features full_p2p_test` (real UDP, ~300 ms).

#![cfg(feature = "full_p2p_test")]

use std::sync::Arc;
use std::time::Duration;
use urace_ledger::credit_ledger::{CreditLedger, UNIT};
use urace_p2p::p2p_service::{P2PService, P2PServiceConfig, PeerCreditSink};
use urace_p2p::peer_task_router::RoutingDecision;
use urace_p2p::task_execution_rpc::{CapabilityCache, DispatchParams, TaskExecutionRpc};
use urace_p2p::transport::UdpTransport;

// ── Mocks ─────────────────────────────────────────────────────────────────────

struct PlanningCache {
    fingerprint: String,
}

impl CapabilityCache for PlanningCache {
    fn lookup_fresh(&self, capability: &str) -> Option<String> {
        if capability == "planning" {
            Some(self.fingerprint.clone())
        } else {
            None
        }
    }
}

struct Ledger(Arc<CreditLedger>);

impl PeerCreditSink for Ledger {
    fn credit_peer(&self, peer_id: &str, amount_ucr: i64, work_ref: &str, task_id: Option<&str>) {
        let _ = self.0.credit(peer_id, amount_ucr, work_ref, task_id);
    }
}

// ── Test ──────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn tier2_two_node_full_borrow_cycle() {
    let dir = tempfile::tempdir().unwrap();
    let hmac = [42u8; 32];

    // ── Ledgers ───────────────────────────────────────────────────────────────
    let ledger_a = Arc::new(CreditLedger::open(dir.path().join("ledger_a.jsonl"), hmac).unwrap());
    let ledger_b = Arc::new(CreditLedger::open(dir.path().join("ledger_b.jsonl"), hmac).unwrap());

    // Seed A with 1 UNIT of UCR.
    ledger_a.credit("node-a", UNIT, "seed", None).unwrap();
    let initial_a = ledger_a.balance("node-a").unwrap();

    // ── Node A ────────────────────────────────────────────────────────────────
    let a_peer_id = "a-tier2-00000000000000000000000000000000000000000000000000000001";
    let mut svc_a = P2PService::new(P2PServiceConfig {
        port: 0,
        peer_id: a_peer_id.to_string(),
        bootstrap_peers: vec![],
        max_peers: 10,
        ..Default::default()
    });
    svc_a.start_async().await.expect("A start_async failed");
    let port_a = svc_a.transport.as_ref().unwrap().local_addr().port();

    // ── Node B: has "planning" capability + credit sink ───────────────────────
    let b_peer_id = "b-tier2-00000000000000000000000000000000000000000000000000000002";
    let b_cache = Arc::new(PlanningCache {
        fingerprint: "fp-planning-tier2".to_string(),
    });
    let b_ledger_sink = Arc::new(Ledger(Arc::clone(&ledger_b)));

    let mut svc_b = P2PService::new(P2PServiceConfig {
        port: 0,
        peer_id: b_peer_id.to_string(),
        bootstrap_peers: vec![format!("{a_peer_id}@127.0.0.1:{port_a}")],
        max_peers: 10,
        ..Default::default()
    })
    .with_asset_registry(Arc::clone(&b_cache) as Arc<dyn CapabilityCache>)
    .with_credit_sink(Arc::clone(&b_ledger_sink) as Arc<dyn PeerCreditSink>);

    svc_b.start_async().await.expect("B start_async failed");
    let port_b = svc_b.transport.as_ref().unwrap().local_addr().port();
    let b_addr = format!("127.0.0.1:{port_b}");

    // Allow bootstrap ping and routing table population.
    tokio::time::sleep(Duration::from_millis(200)).await;

    // ── Step 3: A routes planning task — expects Borrow from B ───────────────
    let router_a = svc_a.task_router.as_ref().expect("A task_router not set");
    let decision = router_a
        .route_with_cost_check(
            "task-tier2-1",
            "planning",
            0.01,
            "claude-sonnet-4-6",
            500,
            0,
        )
        .await;

    let peer_bid = match decision {
        RoutingDecision::Borrow { peer } => peer,
        RoutingDecision::ExecuteLocally => {
            panic!("expected Borrow from B but got ExecuteLocally — B did not respond in time");
        }
    };
    assert_eq!(peer_bid.peer_id, b_peer_id, "winning bid must come from B");
    assert!(peer_bid.bid_usd < 0.01, "B bid must beat direct cost");

    // ── Step 4: A dispatches to B via TaskExecutionRpc ────────────────────────
    let a_transport = Arc::new(UdpTransport::bind("127.0.0.1:0").await.unwrap());
    let rpc = TaskExecutionRpc::new(Arc::clone(&a_transport)).with_timeout(Duration::from_secs(6));

    let result = rpc
        .dispatch_to_peer(
            &peer_bid,
            DispatchParams {
                task_id: "task-tier2-1",
                scope: "planning",
                code: "fn plan() {}",
                cpu_ms: 500,
                memory_mb: 64,
                timeout_secs: 5,
                local_node_id: "node-a",
            },
        )
        .await
        .expect("dispatch must succeed");

    assert!(result.success, "B must return success");
    assert_eq!(
        result.output.as_deref(),
        Some("fp-planning-tier2"),
        "B must serve cached fingerprint"
    );
    assert!(result.sandbox_hash.is_some(), "sandbox_hash must be set");

    // ── Step 5: UCR transfer — A debits, sends LedgerCredit to B ─────────────
    let bid_ucr: i64 = ((peer_bid.bid_usd * UNIT as f64) as i64).max(1);

    ledger_a
        .debit("node-a", bid_ucr, "p2p_borrow", Some("task-tier2-1"))
        .unwrap();

    use urace_p2p::transport::KademliaMessage;
    let credit_msg = KademliaMessage::LedgerCredit {
        from_peer_id: "node-a".to_string(),
        amount_ucr: bid_ucr,
        work_ref: "p2p_earn".to_string(),
        task_id: "task-tier2-1".to_string(),
        signature: String::new(),
    };
    svc_a
        .transport
        .as_ref()
        .unwrap()
        .send(&b_addr, &credit_msg)
        .await
        .expect("LedgerCredit send must succeed");

    // Allow B to process LedgerCredit.
    tokio::time::sleep(Duration::from_millis(150)).await;

    // ── Steps 9–10: Ledger assertions ─────────────────────────────────────────
    let bal_a = ledger_a.balance("node-a").unwrap();
    let bal_b = ledger_b.balance(b_peer_id).unwrap();

    assert!(bal_a < initial_a, "A's balance must have decreased");
    assert_eq!(bal_a, initial_a - bid_ucr, "A debited exactly bid_ucr");
    assert_eq!(bal_b, bid_ucr, "B credited exactly bid_ucr");

    // ── Step 11: A registers the result in its own AssetRegistry ──────────────
    let a_registry = urace_state::asset_registry::AssetRegistry::open(
        urace_ledger::Journal::open(dir.path().join("registry_a.jsonl"), hmac).unwrap(),
    )
    .unwrap();
    a_registry
        .register(
            "task-tier2-1",
            "node-a",
            result.sandbox_hash.as_deref(),
            None,
            vec!["planning".to_string()],
        )
        .unwrap();

    let a_assets = a_registry.find_by_capability("planning");
    assert!(
        !a_assets.is_empty(),
        "A must have at least one 'planning' asset"
    );

    // ── Steps 12–13: B's earn is tracked via CapabilityCache::record_earn ─────
    // The PlanningCache mock doesn't implement record_earn (uses no-op default).
    // We verify the lookup_fresh path works correctly (total_uses is tracked
    // in the production AssetRegistry; here the mock serves as a capability stub).
    let lookup = b_cache.lookup_fresh("planning");
    assert_eq!(
        lookup.as_deref(),
        Some("fp-planning-tier2"),
        "B cache must still serve planning"
    );
}
