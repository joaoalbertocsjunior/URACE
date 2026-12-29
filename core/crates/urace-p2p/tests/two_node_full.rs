//! Full two-node in-process integration test: bid → execute → UCR transfer.
//!
//! Requires `--features full_p2p_test` to run (gated because it uses real UDP sockets
//! and takes ~200 ms due to network round-trips).
//!
//! Flow:
//! 1. Node B starts with a capability cache (planning=fp-abc) and a credit sink.
//! 2. Node A (manual transport, no service loop) routes via `route_with_cost_check`.
//! 3. A gets `RoutingDecision::Borrow { peer: B }`.
//! 4. A dispatches via `TaskExecutionRpc` → B returns cached fingerprint.
//! 5. A debits its own sink and sends `LedgerCredit` to B.
//! 6. B's inbound loop credits B's sink.
//! 7. Assert: A balance decreased, B balance increased.

#![cfg(feature = "full_p2p_test")]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::RwLock;
use urace_p2p::kademlia::{KademliaTable, NodeInfo};
use urace_p2p::p2p_service::{P2PService, P2PServiceConfig, PeerCreditSink};
use urace_p2p::peer_task_router::{PeerTaskRouter, RoutingDecision};
use urace_p2p::task_execution_rpc::{CapabilityCache, DispatchParams, TaskExecutionRpc};
use urace_p2p::transport::{KademliaMessage, UdpTransport};

// ── Shared mocks ──────────────────────────────────────────────────────────────

struct MockCache {
    entries: HashMap<String, String>,
}

impl MockCache {
    fn with_entry(capability: &str, fingerprint: &str) -> Self {
        let mut m = MockCache {
            entries: HashMap::new(),
        };
        m.entries
            .insert(capability.to_owned(), fingerprint.to_owned());
        m
    }
}

impl CapabilityCache for MockCache {
    fn lookup_fresh(&self, capability: &str) -> Option<String> {
        self.entries.get(capability).cloned()
    }
}

struct MockCreditLedger {
    balances: Mutex<HashMap<String, i64>>,
}

impl MockCreditLedger {
    fn new() -> Self {
        MockCreditLedger {
            balances: Mutex::new(HashMap::new()),
        }
    }

    fn set_balance(&self, id: &str, v: i64) {
        self.balances.lock().unwrap().insert(id.to_owned(), v);
    }

    fn balance(&self, id: &str) -> i64 {
        *self.balances.lock().unwrap().get(id).unwrap_or(&0)
    }

    fn debit(&self, id: &str, amount: i64) {
        let mut b = self.balances.lock().unwrap();
        *b.entry(id.to_owned()).or_insert(0) -= amount;
    }
}

impl PeerCreditSink for MockCreditLedger {
    fn credit_peer(&self, peer_id: &str, amount_ucr: i64, _work_ref: &str, _task_id: Option<&str>) {
        let mut b = self.balances.lock().unwrap();
        *b.entry(peer_id.to_owned()).or_insert(0) += amount_ucr;
    }
}

// ── Test ──────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn two_node_full_borrow_cycle() {
    let b_peer_id = "b-full-0000000000000000000000000000000000000000000000000000000000000001";

    // ── Node B: service with cache and credit sink ─────────────────────────
    let b_cache = Arc::new(MockCache::with_entry("planning", "fp-planning-abc"));
    let b_sink = Arc::new(MockCreditLedger::new());

    let mut b_svc = P2PService::new(P2PServiceConfig {
        port: 0,
        bootstrap_peers: vec![],
        relay_only: false,
        peer_id: b_peer_id.to_string(),
        max_peers: 10,
        ..Default::default()
    })
    .with_asset_registry(Arc::clone(&b_cache) as Arc<dyn CapabilityCache>)
    .with_credit_sink(Arc::clone(&b_sink) as Arc<dyn PeerCreditSink>);

    b_svc.start_async().await.expect("B start_async failed");
    let b_port = b_svc.transport.as_ref().unwrap().local_addr().port();
    let b_addr = format!("127.0.0.1:{b_port}");

    // ── Node A: manual transport + routing table with B ────────────────────
    let a_peer_id = "a-full-0000000000000000000000000000000000000000000000000000000000000002";
    let a_transport = Arc::new(UdpTransport::bind("127.0.0.1:0").await.unwrap());
    let a_sink = Arc::new(MockCreditLedger::new());
    a_sink.set_balance("daemon", 10_000);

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

    // Brief pause for B's loop to be ready.
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;

    // ── Step 1: routing decision ───────────────────────────────────────────
    let decision = a_router
        .route_with_cost_check(
            "node-a-goal-1",
            "planning",
            0.01,
            "claude-sonnet-4-6",
            500,
            0,
        )
        .await;

    let peer = match decision {
        RoutingDecision::Borrow { peer } => peer,
        RoutingDecision::ExecuteLocally => {
            panic!("expected Borrow from B but got ExecuteLocally — B did not respond");
        }
    };
    assert_eq!(peer.peer_id, b_peer_id, "winning peer must be B");
    assert!(peer.bid_usd < 0.01, "B's bid must beat direct cost");

    // ── Step 2: task execution dispatch ───────────────────────────────────
    let rpc = TaskExecutionRpc::new(Arc::clone(&a_transport))
        .with_timeout(std::time::Duration::from_secs(6));

    let result = rpc
        .dispatch_to_peer(
            &peer,
            DispatchParams {
                task_id: "node-a-goal-1",
                scope: "planning",
                code: "fn plan() {}",
                cpu_ms: 1000,
                memory_mb: 128,
                timeout_secs: 5,
                local_node_id: "daemon",
            },
        )
        .await
        .expect("dispatch must succeed");

    assert!(result.success, "remote execution must succeed");
    assert_eq!(
        result.output.as_deref(),
        Some("fp-planning-abc"),
        "B must serve cached fingerprint"
    );

    // ── Step 3: UCR transfer ───────────────────────────────────────────────
    let bid_ucr: i64 = 100; // simplified fixed amount for the test
    a_sink.debit("daemon", bid_ucr);

    let credit_msg = KademliaMessage::LedgerCredit {
        from_peer_id: "daemon".to_string(),
        amount_ucr: bid_ucr,
        work_ref: "p2p_earn".to_string(),
        task_id: "node-a-goal-1".to_string(),
        signature: String::new(),
    };
    a_transport
        .send(&b_addr, &credit_msg)
        .await
        .expect("LedgerCredit send failed");

    // Allow B to process the credit message.
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    // ── Step 4: balance assertions ─────────────────────────────────────────
    assert!(
        a_sink.balance("daemon") < 10_000,
        "A's balance must have decreased (debit applied)"
    );
    assert_eq!(
        a_sink.balance("daemon"),
        9_900,
        "A debited exactly bid_ucr=100"
    );
    // B's service credits local_id (= b_peer_id) when it handles LedgerCredit.
    assert!(
        b_sink.balance(b_peer_id) > 0,
        "B's balance must have increased (LedgerCredit applied)"
    );
    assert_eq!(
        b_sink.balance(b_peer_id),
        100,
        "B credited exactly bid_ucr=100"
    );
}
