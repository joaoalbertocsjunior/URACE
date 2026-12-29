//! Integration test: UCR transfer — borrower pays, lender earns.
//!
//! Node A sends a `LedgerCredit` message to Node B after a borrow.
//! B's `P2PService` receives it and credits B's local self-account.
//! Verifies that A's balance decreases and B's balance increases by `bid_ucr`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use urace_p2p::p2p_service::{P2PService, P2PServiceConfig, PeerCreditSink};
use urace_p2p::transport::{KademliaMessage, UdpTransport};

// ── Mock credit ledger ────────────────────────────────────────────────────────

struct MockCreditLedger {
    balances: Mutex<HashMap<String, i64>>,
}

impl MockCreditLedger {
    fn new() -> Self {
        MockCreditLedger {
            balances: Mutex::new(HashMap::new()),
        }
    }

    fn set_balance(&self, peer_id: &str, amount: i64) {
        self.balances
            .lock()
            .unwrap()
            .insert(peer_id.to_string(), amount);
    }

    fn balance(&self, peer_id: &str) -> i64 {
        *self.balances.lock().unwrap().get(peer_id).unwrap_or(&0)
    }

    fn debit(&self, peer_id: &str, amount: i64) {
        let mut b = self.balances.lock().unwrap();
        *b.entry(peer_id.to_string()).or_insert(0) -= amount;
    }
}

impl PeerCreditSink for MockCreditLedger {
    fn credit_peer(&self, peer_id: &str, amount_ucr: i64, _work_ref: &str, _task_id: Option<&str>) {
        let mut b = self.balances.lock().unwrap();
        *b.entry(peer_id.to_string()).or_insert(0) += amount_ucr;
    }
}

// ── Test ──────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn ucr_transfer_borrower_pays_lender_earns() {
    let bid_ucr: i64 = 500;

    // ── Node B: start service with credit sink ─────────────────────────────
    let b_sink = Arc::new(MockCreditLedger::new());
    let mut b_svc = P2PService::new(P2PServiceConfig {
        port: 0,
        bootstrap_peers: vec![],
        relay_only: false,
        peer_id: "daemon".to_string(), // B's self-ID in its own credit ledger
        max_peers: 10,
        ..Default::default()
    })
    .with_credit_sink(Arc::clone(&b_sink) as Arc<dyn PeerCreditSink>);
    b_svc.start_async().await.expect("B start_async failed");
    let b_port = b_svc.transport.as_ref().unwrap().local_addr().port();
    let b_addr = format!("127.0.0.1:{b_port}");

    // ── Node A: manual transport + initial balance ─────────────────────────
    let a_sink = Arc::new(MockCreditLedger::new());
    a_sink.set_balance("daemon", 10_000);

    let a_transport = Arc::new(UdpTransport::bind("127.0.0.1:0").await.unwrap());

    // A debits its own account for the borrow.
    a_sink.debit("daemon", bid_ucr);

    // A sends LedgerCredit to B.
    let credit_msg = KademliaMessage::LedgerCredit {
        from_peer_id: "daemon".to_string(),
        amount_ucr: bid_ucr,
        work_ref: "p2p_earn".to_string(),
        task_id: "task-ucr-1".to_string(),
        signature: String::new(),
    };
    a_transport
        .send(&b_addr, &credit_msg)
        .await
        .expect("send LedgerCredit failed");

    // Allow B's inbound loop to process the message.
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    // ── Assertions ─────────────────────────────────────────────────────────
    assert_eq!(
        a_sink.balance("daemon"),
        9_500,
        "A's balance must decrease by bid_ucr"
    );
    assert_eq!(
        b_sink.balance("daemon"),
        500,
        "B's balance must increase by bid_ucr"
    );
}
