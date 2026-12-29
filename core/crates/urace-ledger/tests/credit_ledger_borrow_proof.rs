//! Settlement proof tests: borrow/earn pattern replays correctly.

use tempfile::tempdir;
use urace_ledger::credit_ledger::{CreditLedger, UNIT};

const KEY: [u8; 32] = *b"urace-borrow-key-32bytes--------";
const INITIAL_BALANCE: i64 = 10 * UNIT;
const BORROW_AMOUNT: i64 = 500;

#[test]
fn credit_ledger_borrow_proof() {
    let dir_a = tempdir().unwrap();
    let dir_b = tempdir().unwrap();
    let path_a = dir_a.path().join("credit_a.jsonl");
    let path_b = dir_b.path().join("credit_b.jsonl");

    // Set up A with initial balance then debit for borrow.
    {
        let ledger_a = CreditLedger::open(&path_a, KEY).unwrap();
        ledger_a
            .credit("daemon", INITIAL_BALANCE, "initial", None)
            .unwrap();
        ledger_a
            .debit("daemon", BORROW_AMOUNT, "p2p_borrow", Some("task-1"))
            .unwrap();
    }

    // B earns from the borrow.
    {
        let ledger_b = CreditLedger::open(&path_b, KEY).unwrap();
        ledger_b
            .credit("daemon", BORROW_AMOUNT, "p2p_earn", Some("task-1"))
            .unwrap();
    }

    // Re-open (replay from journal) and verify balances.
    let ledger_a2 = CreditLedger::open(&path_a, KEY).unwrap();
    let ledger_b2 = CreditLedger::open(&path_b, KEY).unwrap();

    assert_eq!(
        ledger_a2.balance("daemon").unwrap(),
        INITIAL_BALANCE - BORROW_AMOUNT,
        "A's balance must reflect the debit after replay"
    );
    assert_eq!(
        ledger_b2.balance("daemon").unwrap(),
        BORROW_AMOUNT,
        "B's balance must reflect the credit after replay"
    );

    // Both journals must have clean sequence integrity.
    assert!(
        ledger_a2.verify_sequence_integrity(),
        "A's ledger must have clean seq integrity"
    );
    assert!(
        ledger_b2.verify_sequence_integrity(),
        "B's ledger must have clean seq integrity"
    );
}

#[test]
fn ledger_sequence_integrity_tampered_journal() {
    use std::io::Write as _;

    let dir = tempdir().unwrap();
    let path = dir.path().join("tampered.jsonl");

    // Write a valid entry.
    let ledger = CreditLedger::open(&path, KEY).unwrap();
    ledger.credit("daemon", UNIT, "initial", None).unwrap();
    drop(ledger);

    // Inject a fake entry with a gap (seq skips from 0 to 5).
    let fake_entry = r#"{"kind":"CREDIT","payload":{"amount_ucr":100,"peer_id":"daemon","reason":"fake","reference_id":null,"at":"0","entry_id":"fake-id"},"seq":5,"hmac":"deadbeef"}"#;
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    writeln!(file, "{fake_entry}").unwrap();
    drop(file);

    let ledger2 = CreditLedger::open(&path, KEY).unwrap();
    assert!(
        !ledger2.verify_sequence_integrity(),
        "tampered journal (seq gap + bad HMAC) must fail integrity check"
    );
}
