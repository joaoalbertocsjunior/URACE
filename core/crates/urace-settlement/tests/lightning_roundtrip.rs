#![cfg(feature = "lightning")]
//! Two-node ldk-node round-trip payment test.
//!
//! Requires a live Lightning environment (Regtest). Run with:
//!   cargo test -p urace-settlement --test lightning_roundtrip -- --ignored

#[cfg(feature = "lightning")]
mod roundtrip {
    use urace_settlement::lightning::LightningSettlementAdapter;

    /// Node A generates an invoice; Node B pays it; Node A polls for confirmation.
    ///
    /// Both nodes run on Network::Regtest in isolated TempDirs.
    /// Run with: cargo test -p urace-settlement --test lightning_roundtrip -- --ignored
    #[test]
    #[ignore = "requires live ldk-node Regtest environment"]
    fn lightning_two_node_roundtrip_payment() {
        let dir_a = tempfile::tempdir().expect("tempdir a");
        let dir_b = tempfile::tempdir().expect("tempdir b");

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

        // Node B generates an invoice for 1000 sats.
        let invoice = node_b
            .create_invoice(1000, "roundtrip-test")
            .expect("create_invoice");
        assert!(
            invoice.starts_with("lnbc")
                || invoice.starts_with("lntb")
                || invoice.starts_with("lnbcrt"),
            "invoice must be a valid BOLT-11 string, got: {invoice}"
        );

        // Node A pays the invoice.
        let payment_id = node_a.pay_invoice(&invoice).expect("pay_invoice");
        assert!(!payment_id.is_empty(), "payment_id must be non-empty");

        // Poll node_a for payment success — 100 ms intervals, 10 s timeout.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut confirmed = false;
        while std::time::Instant::now() < deadline {
            if node_a.check_payment(&payment_id) {
                confirmed = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(
            confirmed,
            "payment {payment_id} did not reach Succeeded status within 10s"
        );
    }
}
