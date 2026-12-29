// Concurrent double-spend test (Item 23-D).
//
// Two threads race to debit the same balance from the same peer.
// The CreditLedger uses a Mutex for read-modify-write; exactly one thread
// must succeed and the other must receive InsufficientBalance.

use std::sync::{Arc, Barrier};
use urace_ledger::{CreditError, CreditLedger};

fn hmac_key() -> [u8; 32] {
    // Deterministic test key — not secret.
    *b"test-double-spend-key-xxxxxxxxxx"
}

#[test]
fn concurrent_debit_exactly_one_succeeds() {
    let dir = tempfile::tempdir().expect("tempdir");
    let journal_path = dir.path().join("ledger.jsonl");

    let ledger = Arc::new(CreditLedger::open(&journal_path, hmac_key()).expect("open ledger"));

    // Credit the peer with exactly the amount we'll try to debit twice.
    let peer = "peer-double-spend-test";
    let spend_amount: i64 = 1_000_000; // 0.01 UCR

    ledger
        .credit(peer, spend_amount, "initial balance", None)
        .expect("credit must succeed");

    // Synchronization barrier: both threads start the debit at the same instant.
    let barrier = Arc::new(Barrier::new(2));

    let handles: Vec<_> = (0..2)
        .map(|i| {
            let ledger_clone = Arc::clone(&ledger);
            let barrier_clone = Arc::clone(&barrier);
            let peer_id = peer.to_owned();

            std::thread::spawn(move || {
                barrier_clone.wait(); // synchronize start
                ledger_clone.debit(
                    &peer_id,
                    spend_amount,
                    &format!("concurrent spend attempt {i}"),
                    None,
                )
            })
        })
        .collect();

    let results: Vec<_> = handles
        .into_iter()
        .map(|h| h.join().expect("thread panicked"))
        .collect();

    let ok_count = results.iter().filter(|r| r.is_ok()).count();
    let err_count = results.iter().filter(|r| r.is_err()).count();

    assert_eq!(
        ok_count, 1,
        "exactly one debit must succeed; got {ok_count} successes"
    );
    assert_eq!(
        err_count, 1,
        "exactly one debit must fail; got {err_count} failures"
    );

    // The failing result must be InsufficientBalance (not some other error).
    for result in &results {
        if let Err(e) = result {
            assert!(
                matches!(e, CreditError::InsufficientBalance { .. }),
                "losing thread must get InsufficientBalance, got: {e:?}"
            );
        }
    }

    // Final balance must be exactly 0 (one successful debit).
    let final_balance = ledger.balance(peer).expect("balance check");
    assert_eq!(
        final_balance, 0,
        "final balance must be 0 after one successful debit"
    );
}

#[test]
fn concurrent_credit_both_succeed() {
    // Sanity: concurrent credits to the same peer must both succeed
    // (credits never fail on balance — they always append).
    let dir = tempfile::tempdir().expect("tempdir");
    let journal_path = dir.path().join("credits.jsonl");
    let ledger = Arc::new(CreditLedger::open(&journal_path, hmac_key()).expect("open ledger"));

    let peer = "peer-concurrent-credit";
    let barrier = Arc::new(Barrier::new(2));

    let handles: Vec<_> = (0..2)
        .map(|i| {
            let l = Arc::clone(&ledger);
            let b = Arc::clone(&barrier);
            let p = peer.to_owned();
            std::thread::spawn(move || {
                b.wait();
                l.credit(&p, 500_000, &format!("credit-{i}"), None)
            })
        })
        .collect();

    let results: Vec<_> = handles
        .into_iter()
        .map(|h| h.join().expect("thread panicked"))
        .collect();

    for r in &results {
        assert!(r.is_ok(), "concurrent credit must not fail: {r:?}");
    }

    let final_balance = ledger.balance(peer).expect("balance");
    assert_eq!(final_balance, 1_000_000, "both credits must be recorded");
}
