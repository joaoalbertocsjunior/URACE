#![cfg(feature = "lightning")]
//! Sprint 190 — Lightning testnet credential validation.
//!
//! Tests in this file require `STRIKE_API_KEY` env var to run.
//! Without it they are marked `#[ignore]` and the suite passes silently.

#[cfg(feature = "lightning")]
mod testnet {
    use urace_settlement::lightning::LightningSettlementAdapter;

    #[ignore = "requires STRIKE_API_KEY env var"]
    #[tokio::test]
    async fn lightning_testnet_connect_env_gated() {
        let api_key = std::env::var("STRIKE_API_KEY").expect("STRIKE_API_KEY required");
        let adapter = LightningSettlementAdapter::connect_testnet(&api_key)
            .await
            .expect("should connect to Strike sandbox");
        let health = adapter.ping().await;
        assert!(health.is_ok(), "ping failed: {:?}", health);
    }
}

// Without the lightning feature the test is a no-op — the suite still passes.
#[cfg(not(feature = "lightning"))]
#[test]
fn lightning_feature_not_enabled_noop() {}
