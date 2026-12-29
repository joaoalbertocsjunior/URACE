//! Integration tests: borrow execution — deliver cached or executed result.
//!
//! Tests the full cycle: A dispatches via TaskExecutionRpc to B;
//! B serves from its capability cache or executor and returns a result with sandbox_hash.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use urace_p2p::p2p_service::{P2PService, P2PServiceConfig};
use urace_p2p::task_execution_rpc::{CapabilityCache, DispatchParams, TaskExecutionRpc};
use urace_p2p::transport::UdpTransport;

// ── Mock capability cache ─────────────────────────────────────────────────────

/// Simple mock: maps capability → fingerprint.
struct MockCache {
    entries: HashMap<String, String>,
    lookup_count: Mutex<usize>,
}

impl MockCache {
    fn new() -> Self {
        MockCache {
            entries: HashMap::new(),
            lookup_count: Mutex::new(0),
        }
    }

    fn insert(&mut self, capability: &str, fingerprint: &str) {
        self.entries
            .insert(capability.to_owned(), fingerprint.to_owned());
    }

    fn lookup_count(&self) -> usize {
        *self.lookup_count.lock().unwrap()
    }
}

impl CapabilityCache for MockCache {
    fn lookup_fresh(&self, capability: &str) -> Option<String> {
        *self.lookup_count.lock().unwrap() += 1;
        self.entries.get(capability).cloned()
    }
}

// ── Helpers ───────────────────────────────────────────────────────────────────

async fn start_b_service(cache: Arc<dyn CapabilityCache>) -> (P2PService, String) {
    let peer_id = "b-borrow-00000000000000000000000000000000000000000000000000000001";
    let mut svc = P2PService::new(P2PServiceConfig {
        port: 0,
        bootstrap_peers: vec![],
        relay_only: false,
        peer_id: peer_id.to_string(),
        max_peers: 10,
        ..Default::default()
    })
    .with_asset_registry(cache);
    svc.start_async().await.expect("B start_async failed");
    let port = svc.transport.as_ref().unwrap().local_addr().port();
    let addr = format!("127.0.0.1:{port}");
    (svc, addr)
}

fn make_bid(peer_id: &str, addr: &str) -> urace_p2p::peer_task_router::TaskBid {
    urace_p2p::peer_task_router::TaskBid {
        peer_id: peer_id.to_string(),
        peer_addr: addr.to_string(),
        task_id: "task-borrow-1".to_string(),
        bid_usd: 0.001,
        capability_attestation: "subprocess".to_string(),
        transaction_id: "tx-borrow-1".to_string(),
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn borrow_deliver_from_cache() {
    // B has a cached "planning" asset — should serve without executing.
    let mut mock = MockCache::new();
    mock.insert("planning", "fp-planning-cached-abc123");
    let cache = Arc::new(mock);

    let b_peer_id = "b-borrow-00000000000000000000000000000000000000000000000000000001";
    let (_b_svc, b_addr) = start_b_service(Arc::clone(&cache) as Arc<dyn CapabilityCache>).await;

    // A: manual transport + RPC (no service loop so it exclusively receives responses).
    let a_transport = Arc::new(UdpTransport::bind("127.0.0.1:0").await.unwrap());
    let rpc = TaskExecutionRpc::new(Arc::clone(&a_transport))
        .with_timeout(std::time::Duration::from_secs(6));

    tokio::time::sleep(std::time::Duration::from_millis(50)).await;

    let bid = make_bid(b_peer_id, &b_addr);
    let result = rpc
        .dispatch_to_peer(
            &bid,
            DispatchParams {
                task_id: "task-borrow-1",
                scope: "planning",
                code: "fn plan() {}",
                cpu_ms: 1000,
                memory_mb: 128,
                timeout_secs: 5,
                local_node_id: "a-node",
            },
        )
        .await
        .expect("dispatch must succeed");

    assert!(result.success, "cache hit must return success");
    assert_eq!(
        result.output.as_deref(),
        Some("fp-planning-cached-abc123"),
        "output must be the cached fingerprint"
    );
    assert!(
        result.sandbox_hash.is_some(),
        "sandbox_hash must be set from fingerprint"
    );
    assert_eq!(result.tokens_used, Some(0), "cache hit uses 0 tokens");
}

#[tokio::test]
async fn borrow_deliver_via_executor() {
    // B has no cache for "implementation" — falls back to echo stub.
    let cache = Arc::new(MockCache::new()); // empty cache

    let b_peer_id = "b-borrow-00000000000000000000000000000000000000000000000000000002";
    let mut svc = P2PService::new(P2PServiceConfig {
        port: 0,
        bootstrap_peers: vec![],
        relay_only: false,
        peer_id: b_peer_id.to_string(),
        max_peers: 10,
        ..Default::default()
    })
    .with_asset_registry(Arc::clone(&cache) as Arc<dyn CapabilityCache>);
    // No executor attached — uses echo stub path.
    svc.start_async().await.expect("B start_async failed");
    let b_port = svc.transport.as_ref().unwrap().local_addr().port();
    let b_addr = format!("127.0.0.1:{b_port}");

    let a_transport = Arc::new(UdpTransport::bind("127.0.0.1:0").await.unwrap());
    let rpc = TaskExecutionRpc::new(Arc::clone(&a_transport))
        .with_timeout(std::time::Duration::from_secs(6));

    tokio::time::sleep(std::time::Duration::from_millis(50)).await;

    let bid = make_bid(b_peer_id, &b_addr);
    let result = rpc
        .dispatch_to_peer(
            &bid,
            DispatchParams {
                task_id: "task-borrow-1",
                scope: "implementation",
                code: "fn execute() {}",
                cpu_ms: 1000,
                memory_mb: 128,
                timeout_secs: 5,
                local_node_id: "a-node",
            },
        )
        .await
        .expect("dispatch must succeed");

    assert!(result.success, "executor/stub path must return success");
    assert!(
        result.output.as_deref().unwrap_or("").starts_with("stub:"),
        "without executor, output must be echo stub"
    );
    assert!(
        result.sandbox_hash.is_some(),
        "sandbox_hash must be derived from stub output"
    );
}
