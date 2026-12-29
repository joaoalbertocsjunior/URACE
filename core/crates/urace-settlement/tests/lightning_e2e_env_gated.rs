#![cfg(feature = "lightning")]
//! Environment-gated end-to-end Lightning + CreditLedger test.
//!
//! Skips gracefully unless `LIGHTNING_TESTNET=1` is set.
//!
//! Run the full flow:
//!   LIGHTNING_TESTNET=1 cargo test -p urace-settlement --test lightning_e2e_env_gated

#[cfg(feature = "lightning")]
mod e2e {
    use urace_ledger::CreditLedger;
    use urace_settlement::lightning::LightningSettlementAdapter;

    fn should_run() -> bool {
        std::env::var("LIGHTNING_TESTNET").ok() == Some("1".into())
    }

    /// Full flow: invoice → payment → check_payment() → CreditLedger entry.
    ///
    /// Skips gracefully when LIGHTNING_TESTNET is not set.
    #[test]
    fn lightning_e2e_with_credit_ledger() {
        if !should_run() {
            eprintln!("LIGHTNING_TESTNET not set — skipping e2e test");
            return;
        }

        let ledger_dir = tempfile::tempdir().expect("ledger tempdir");
        let hmac_key = [42u8; 32];
        let ledger = CreditLedger::open(ledger_dir.path().join("credit_ledger.jsonl"), hmac_key)
            .expect("open CreditLedger");

        let dir_a = tempfile::tempdir().expect("node_a tempdir");
        let dir_b = tempfile::tempdir().expect("node_b tempdir");

        let node_a = LightningSettlementAdapter::new_with_network(
            dir_a.path().to_str().unwrap(),
            ldk_node::bitcoin::Network::Regtest,
        )
        .expect("node_a start");

        let node_b = LightningSettlementAdapter::new_with_network(
            dir_b.path().to_str().unwrap(),
            ldk_node::bitcoin::Network::Regtest,
        )
        .expect("node_b start");

        // Node B generates invoice for 5000 sats.
        let invoice = node_b
            .create_invoice(5000, "e2e-test")
            .expect("create_invoice");

        let baseline = ledger.balance("daemon").expect("baseline balance");

        // Node A pays the invoice.
        let payment_id = node_a.pay_invoice(&invoice).expect("pay_invoice");
        assert!(!payment_id.is_empty(), "payment_id must be non-empty");

        // Poll for confirmation — 100 ms intervals, 10 s timeout.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut confirmed = false;
        while std::time::Instant::now() < deadline {
            if node_a.check_payment(&payment_id) {
                confirmed = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(confirmed, "payment {payment_id} did not succeed within 10s");

        // Record the payment in the credit ledger.
        let entry = ledger
            .credit(
                "daemon",
                5000,
                "lightning_payment_success",
                Some(&payment_id),
            )
            .expect("ledger credit");

        assert_eq!(entry.amount_ucr, 5000, "entry amount must match");
        assert_eq!(entry.peer_id, "daemon", "entry peer_id must be daemon");

        let new_balance = ledger.balance("daemon").expect("new balance");
        assert_eq!(
            new_balance,
            baseline + 5000,
            "balance must increase by exact payment amount"
        );
    }
}
