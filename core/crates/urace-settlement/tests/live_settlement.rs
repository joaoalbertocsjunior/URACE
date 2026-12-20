#![cfg(feature = "lightning")]
//! Live settlement test — requires STRIKE_API_KEY env var pointing to Strike sandbox.
//! Skip silently when the key is absent.
//!
//! Run:
//!   STRIKE_API_KEY=sk_test_... \
//!   STRIKE_TEST_INVOICE=lnbc... \
//!   cargo test -p urace-settlement --features live_settlement_test -- live_lightning_settle_real_api

#[cfg(feature = "live_settlement_test")]
mod live {
    use urace_settlement::managed_lightning::{LightningProvider, ManagedLightningClient};
    use urace_settlement::settlement_manager::SettlementManager;
    use urace_settlement::SettlementRail;

    #[test]
    fn live_lightning_settle_real_api() {
        let key = match std::env::var("STRIKE_API_KEY") {
            Ok(k) if !k.trim().is_empty() => k,
            _ => {
                eprintln!("STRIKE_API_KEY not set — skipping live settlement test");
                return;
            }
        };

        let client = ManagedLightningClient::with_config(
            LightningProvider::Custom,
            "https://api.dev.strike.me".to_string(),
            &key,
        );
        let manager = SettlementManager {
            rail: SettlementRail::Lightning,
            evm: None,
            mesh_llm: None,
            managed_lightning: Some(client),
            #[cfg(feature = "lightning")]
            lightning_adapter: None,
            settling: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            pool_balance_units: 0,
            outstanding_ucr_units: 0,
        };

        // STRIKE_TEST_INVOICE must be a valid BOLT-11 test invoice from the Strike sandbox.
        let test_invoice = std::env::var("STRIKE_TEST_INVOICE")
            .unwrap_or_else(|_| {
                eprintln!("STRIKE_TEST_INVOICE not set — skipping live settlement test");
                String::new()
            });
        if test_invoice.is_empty() {
            return;
        }

        let result = manager.settle(1, &test_invoice, "live-test-work-ref");
        assert!(
            result.tx_hash.is_some(),
            "live settlement must return tx_hash: {result:?}"
        );
        assert_eq!(result.rail, SettlementRail::Lightning);
        println!("live settlement tx_hash: {:?}", result.tx_hash);
    }
}
