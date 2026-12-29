//! Sprint 157 — transient settlement retry tests.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use urace_settlement::SettlementError;

/// Helper: simulates a function that returns Transient N times then a permanent error.
async fn settle_with_retry<F>(mut f: F) -> (u32, Result<(), SettlementError>)
where
    F: FnMut() -> Result<(), SettlementError>,
{
    let mut attempts = 0u32;
    loop {
        match f() {
            Ok(v) => return (attempts, Ok(v)),
            Err(ref e) if e.is_transient() && attempts < 3 => {
                attempts += 1;
            }
            Err(e) => return (attempts, Err(e)),
        }
    }
}

#[tokio::test]
async fn transient_error_retries_three_times() {
    let call_count = Arc::new(AtomicU32::new(0));
    let cc = Arc::clone(&call_count);

    // Returns Transient on calls 1-3, then a permanent error on call 4.
    let (attempts, result) = settle_with_retry(move || {
        let n = cc.fetch_add(1, Ordering::SeqCst) + 1;
        if n <= 3 {
            Err(SettlementError::Transient(format!("hiccup #{n}")))
        } else {
            Err(SettlementError::Rpc("permanent".into()))
        }
    })
    .await;

    assert_eq!(attempts, 3, "must have retried exactly 3 times");
    assert!(result.is_err(), "must fail after exhausting retries");
    assert_eq!(
        call_count.load(Ordering::SeqCst),
        4,
        "closure called 4 times total"
    );
}

#[tokio::test]
async fn transient_is_retryable_permanent_is_not() {
    assert!(SettlementError::Transient("x".into()).is_transient());
    assert!(SettlementError::NetworkError("x".into()).is_transient());
    assert!(SettlementError::RpcUnavailable("x".into()).is_transient());
    assert!(!SettlementError::Rpc("x".into()).is_transient());
    assert!(!SettlementError::ContractError("x".into()).is_transient());
}
