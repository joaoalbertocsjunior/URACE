//! ManagedLightningClient — Strike/Voltage-compatible managed Lightning API client.
//!
//! Abstracts over managed Lightning service providers (Strike, Voltage) that
//! expose a REST API for BOLT-11 invoice generation and payment. The API key
//! is loaded from an environment variable — never hardcoded.
//!
//! # Settlement rail
//! This module registers the `"managed_lightning"` settlement rail, which is
//! prioritised between `"mesh_llm_passthrough"` (rail 1) and `"evm"` (rail 2).
//!
//! # API key
//! Set `STRIKE_API_KEY` or `VOLTAGE_API_KEY` in the operator environment.
//! The client reads the key at construction time; failing to find any key
//! returns a `NotConfigured` error.
//!
//! # Invoice payment
//! `pay_invoice_blocking` sends a POST to `{base_url}/v1/payments` with the
//! BOLT-11 string. The request uses the API key in the `Authorization` header.

use crate::{SettlementError, SettlementRail, SettlementResult};
use serde::{Deserialize, Serialize};

// ── Retry helper ──────────────────────────────────────────────────────────────

/// Retry `op` up to `attempts` times with exponential back-off starting at
/// `base_delay_ms` milliseconds (doubles on each attempt: 1s, 2s, 4s, …).
///
/// Only network/timeout errors are retried — `NotConfigured` and other
/// permanent errors (e.g. 401/403 auth failures) are returned immediately.
fn with_retry<T, F>(attempts: u8, base_delay_ms: u64, op: F) -> Result<T, SettlementError>
where
    F: Fn() -> Result<T, SettlementError>,
{
    let mut last_err = SettlementError::NetworkError("no attempts made".into());
    let mut delay_ms = base_delay_ms;
    for attempt in 0..attempts {
        match op() {
            Ok(val) => return Ok(val),
            Err(e) => {
                // Permanent errors — do not retry.
                if !is_retryable(&e) {
                    return Err(e);
                }
                last_err = e;
                if attempt + 1 < attempts {
                    std::thread::sleep(std::time::Duration::from_millis(delay_ms));
                    delay_ms *= 2;
                }
            }
        }
    }
    Err(last_err)
}

/// Returns `true` for transient errors that are safe to retry.
///
/// `NotConfigured` and RPC-level errors (bad params, auth) are permanent and
/// must NOT be retried.
fn is_retryable(e: &SettlementError) -> bool {
    matches!(e, SettlementError::NetworkError(_))
}

/// Settlement rail identifier for managed Lightning providers.
pub const MANAGED_LIGHTNING_RAIL: &str = "managed_lightning";

/// Supported managed Lightning providers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LightningProvider {
    Strike,
    Voltage,
    Custom,
}

impl LightningProvider {
    /// Default base URL for the provider's REST API.
    pub fn default_base_url(&self) -> &'static str {
        match self {
            LightningProvider::Strike => "https://api.strike.me",
            LightningProvider::Voltage => "https://api.voltage.cloud",
            LightningProvider::Custom => "",
        }
    }

    /// Environment variable name used to load the API key for this provider.
    pub fn api_key_env_var(&self) -> &'static str {
        match self {
            LightningProvider::Strike => "STRIKE_API_KEY",
            LightningProvider::Voltage => "VOLTAGE_API_KEY",
            LightningProvider::Custom => "LIGHTNING_API_KEY",
        }
    }
}

/// A managed Lightning invoice payment response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManagedLightningReceipt {
    pub payment_id: String,
    pub state: String,
    pub amount_msat: u64,
    pub provider: String,
}

/// ManagedLightningClient — connects to a managed Lightning provider.
pub struct ManagedLightningClient {
    provider: LightningProvider,
    base_url: String,
    api_key: String,
}

impl ManagedLightningClient {
    /// Construct a client, reading the API key from the provider's env var.
    ///
    /// Returns `Err(NotConfigured)` if the env var is not set.
    pub fn from_env(provider: LightningProvider) -> Result<Self, SettlementError> {
        let env_var = provider.api_key_env_var();
        let api_key = std::env::var(env_var).map_err(|_| {
            SettlementError::NotConfigured(format!(
                "managed Lightning API key not set: env var {env_var} is missing"
            ))
        })?;
        let base_url = provider.default_base_url().to_owned();
        Ok(ManagedLightningClient {
            provider,
            base_url,
            api_key,
        })
    }

    /// Construct a client with an explicit base URL and API key.
    ///
    /// For testing or custom providers.
    pub fn with_config(
        provider: LightningProvider,
        base_url: impl Into<String>,
        api_key: impl Into<String>,
    ) -> Self {
        ManagedLightningClient {
            provider,
            base_url: base_url.into(),
            api_key: api_key.into(),
        }
    }

    /// Pay a BOLT-11 invoice via the managed provider API (blocking).
    ///
    /// POSTs to `{base_url}/v1/payments` with the invoice in the body.
    /// Uses Bearer token authentication from the API key.
    ///
    /// Retries up to 3 times (1s, 2s, 4s back-off) on network/timeout errors.
    /// Auth errors (401/403) and bad-request errors are NOT retried.
    ///
    /// Returns a `SettlementResult` — does not panic on API errors.
    pub fn pay_invoice_blocking(
        &self,
        bolt11: &str,
        amount_msat: u64,
    ) -> SettlementResult {
        let url = format!("{}/v1/payments", self.base_url);

        let body = serde_json::json!({
            "bolt11": bolt11,
            "amount_msat": amount_msat,
        });

        let attempt = || -> Result<serde_json::Value, SettlementError> {
            let client = reqwest::blocking::Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                .build()
                .map_err(|e| SettlementError::NetworkError(format!("http client build: {e}")))?;

            let resp = client
                .post(&url)
                .bearer_auth(&self.api_key)
                .json(&body)
                .send()
                .map_err(|e| SettlementError::NetworkError(format!("request failed: {e}")))?;

            // 4xx responses are permanent failures — do not retry.
            let status = resp.status();
            if status.is_client_error() {
                return Err(SettlementError::RpcError(format!(
                    "client error {}: auth or bad request",
                    status.as_u16()
                )));
            }

            resp.json::<serde_json::Value>()
                .map_err(|e| SettlementError::NetworkError(format!("response parse: {e}")))
        };

        match with_retry(3, 1_000, attempt) {
            Ok(json) => {
                let payment_id = json
                    .get("payment_id")
                    .or_else(|| json.get("id"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("unknown")
                    .to_owned();
                let state = json
                    .get("state")
                    .or_else(|| json.get("status"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("unknown")
                    .to_owned();
                SettlementResult {
                    status: state,
                    tx_hash: Some(payment_id),
                    error: None,
                    rail: SettlementRail::Lightning,
                }
            }
            Err(e) => SettlementResult {
                status: "error".into(),
                tx_hash: None,
                error: Some(e.to_string()),
                rail: SettlementRail::Lightning,
            },
        }
    }

    /// Generate a BOLT-11 receive invoice via the managed provider API (blocking).
    ///
    /// POSTs to `{base_url}/v1/invoices` and returns the BOLT-11 string on success.
    ///
    /// Retries up to 3 times (1s, 2s, 4s back-off) on network/timeout errors.
    /// Auth errors (401/403) and bad-request errors are NOT retried.
    pub fn generate_invoice_blocking(
        &self,
        amount_msat: u64,
        description: &str,
    ) -> Result<String, SettlementError> {
        let url = format!("{}/v1/invoices", self.base_url);

        let body = serde_json::json!({
            "amount": amount_msat,
            "description": description,
        });

        let attempt = || -> Result<serde_json::Value, SettlementError> {
            let client = reqwest::blocking::Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                .build()
                .map_err(|e| SettlementError::NetworkError(e.to_string()))?;

            let resp = client
                .post(&url)
                .bearer_auth(&self.api_key)
                .json(&body)
                .send()
                .map_err(|e| SettlementError::NetworkError(e.to_string()))?;

            // 4xx responses are permanent failures — do not retry.
            let status = resp.status();
            if status.is_client_error() {
                return Err(SettlementError::RpcError(format!(
                    "client error {}: auth or bad request",
                    status.as_u16()
                )));
            }

            resp.json::<serde_json::Value>()
                .map_err(|e| SettlementError::NetworkError(format!("response parse: {e}")))
        };

        let resp = with_retry(3, 1_000, attempt)?;

        resp.get("bolt11")
            .or_else(|| resp.get("payment_request"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_owned())
            .ok_or_else(|| SettlementError::RpcError("no bolt11 in response".into()))
    }

    pub fn provider(&self) -> &LightningProvider {
        &self.provider
    }

    pub fn rail_name() -> &'static str {
        MANAGED_LIGHTNING_RAIL
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_env_fails_when_key_not_set() {
        // Ensure the env var is not set in the test environment.
        std::env::remove_var("STRIKE_API_KEY");
        let result = ManagedLightningClient::from_env(LightningProvider::Strike);
        assert!(matches!(result, Err(SettlementError::NotConfigured(_))));
    }

    #[test]
    fn from_env_succeeds_when_key_is_set() {
        std::env::set_var("VOLTAGE_API_KEY", "test-key-abc123");
        let client = ManagedLightningClient::from_env(LightningProvider::Voltage).unwrap();
        assert_eq!(client.provider(), &LightningProvider::Voltage);
        std::env::remove_var("VOLTAGE_API_KEY");
    }

    #[test]
    fn rail_name_is_managed_lightning() {
        assert_eq!(ManagedLightningClient::rail_name(), MANAGED_LIGHTNING_RAIL);
        assert_eq!(MANAGED_LIGHTNING_RAIL, "managed_lightning");
    }

    #[test]
    fn provider_base_urls_are_non_empty() {
        for provider in [LightningProvider::Strike, LightningProvider::Voltage] {
            assert!(!provider.default_base_url().is_empty());
        }
    }

    #[test]
    fn provider_env_var_names_are_valid() {
        assert_eq!(LightningProvider::Strike.api_key_env_var(), "STRIKE_API_KEY");
        assert_eq!(LightningProvider::Voltage.api_key_env_var(), "VOLTAGE_API_KEY");
        assert_eq!(LightningProvider::Custom.api_key_env_var(), "LIGHTNING_API_KEY");
    }

    #[test]
    fn pay_invoice_fails_gracefully_on_bad_url() {
        // With a base_url that cannot connect, we expect an error result (not a panic).
        let client = ManagedLightningClient::with_config(
            LightningProvider::Custom,
            "http://127.0.0.1:1", // port 1 is always refused
            "dummy-key",
        );
        let result = client.pay_invoice_blocking("lnbc1...", 1000);
        assert_eq!(result.status, "error");
        assert!(result.error.is_some());
    }
}
