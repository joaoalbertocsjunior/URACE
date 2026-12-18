/// Sprint 83 — verify record_earn is called on serve_request cache hit.

use std::sync::{Arc, Mutex};
use urace_p2p::task_execution_rpc::{
    CapabilityCache, RemoteExecutionRequest, ServeParams, serve_request,
};

struct TrackingCache {
    fingerprint: Option<String>,
    earn_calls: Mutex<Vec<(String, String, u64)>>,
}

impl TrackingCache {
    fn new(fingerprint: Option<&str>) -> Self {
        TrackingCache {
            fingerprint: fingerprint.map(str::to_owned),
            earn_calls: Mutex::new(Vec::new()),
        }
    }

    fn earn_calls(&self) -> Vec<(String, String, u64)> {
        self.earn_calls.lock().unwrap().clone()
    }
}

impl CapabilityCache for TrackingCache {
    fn lookup_fresh(&self, _capability: &str) -> Option<String> {
        self.fingerprint.clone()
    }

    fn record_earn(&self, capability: &str, requester_peer_id: &str, earn_units: u64) {
        self.earn_calls.lock().unwrap().push((
            capability.to_owned(),
            requester_peer_id.to_owned(),
            earn_units,
        ));
    }
}

fn make_req(scope: &str, code: &str, requester_peer_id: &str) -> RemoteExecutionRequest {
    RemoteExecutionRequest {
        task_id: "task-1".into(),
        scope: scope.into(),
        code: code.into(),
        cpu_ms: 0,
        memory_mb: 0,
        timeout_secs: 10,
        transaction_id: "txid-1".into(),
        requester_peer_id: requester_peer_id.into(),
        delegation_credential: None,
    }
}

#[test]
fn borrow_accounting_earn_called_on_cache_hit() {
    let cache = TrackingCache::new(Some("fingerprint-abc"));
    let req = make_req("planning", "do some planning work", "peer-a");

    let result = serve_request(ServeParams { req: &req }, Some(&cache), None);

    assert!(result.success);
    let calls = cache.earn_calls();
    assert_eq!(calls.len(), 1, "record_earn should be called once");
    let (cap, requester, units) = &calls[0];
    assert_eq!(cap, "planning");
    assert_eq!(requester, "peer-a");
    assert!(*units >= 1, "earn_units must be >= 1");
}

#[test]
fn borrow_accounting_no_earn_on_cache_miss() {
    let cache = TrackingCache::new(None); // no cache entry
    let req = make_req("planning", "do some planning work", "peer-a");

    let result = serve_request(ServeParams { req: &req }, Some(&cache), None);

    // Falls through to stub execution (no executor configured).
    let _ = result;
    let calls = cache.earn_calls();
    assert_eq!(calls.len(), 0, "record_earn should not be called on miss");
}
