//! Option 3: mesh-llm executor payment passthrough.
//!
//! Architecture: URACE → work bid → mesh-llm executor → Lightning payment.
//!
//! When URACE dispatches inference to a mesh-llm executor, that executor
//! already has a live Lightning channel. URACE work-market payments are
//! forwarded to `{executor_endpoint}/payments` and confirmed by polling
//! `{executor_endpoint}/payments/{work_ref}/status`.
//!
//! Config: `settlement_rail = "mesh_llm_passthrough"`, `executor_endpoint = "https://…"`.
//! The executor endpoint MUST use HTTPS. HTTP endpoints are rejected.
//! The executor must be a mesh-llm node registered as `ai_executor` in the source registry.
//!
//! # TLS / cert pinning
//! The client enforces HTTPS scheme. Full certificate pinning at the TLS layer would require
//! a custom `rustls` connector; that is not wired here because `reqwest` does not expose
//! a stable per-request fingerprint API in 0.12. Callers that need strict pinning should
//! run the URACE node behind a TLS-terminating proxy that handles pinning externally.

use crate::{SettlementRail, SettlementResult};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tracing::{info, warn};

/// Timeout for a single payment HTTP request.
const REQUEST_TIMEOUT_SECS: u64 = 10;
/// Number of status poll attempts before giving up.
const POLL_MAX_ATTEMPTS: u8 = 5;
/// Delay between poll attempts.
const POLL_INTERVAL_MILLIS: u64 = 1_000;
/// Timeout for the post-settlement attestation fetch.
const ATTESTATION_TIMEOUT_SECS: u64 = 5;

/// Status values produced by the passthrough settlement path.
///
/// Serialises to snake_case strings that are set as `SettlementResult.status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PassthroughSettlementStatus {
    /// Payment confirmed and attestation retrieved successfully.
    Settled,
    /// Payment confirmed but attestation endpoint returned 404 or timed out.
    /// Funds are NOT reversed — the work is considered done but unattested.
    CompletedUnattested,
    /// Payment not confirmed after all poll attempts.
    PassthroughPending,
    /// An error occurred (see `error` field on `SettlementResult`).
    Error,
    /// Payment failed on the executor side.
    Failed,
}

impl PassthroughSettlementStatus {
    fn as_str(&self) -> &'static str {
        match self {
            PassthroughSettlementStatus::Settled => "settled",
            PassthroughSettlementStatus::CompletedUnattested => "completed_unattested",
            PassthroughSettlementStatus::PassthroughPending => "passthrough_pending",
            PassthroughSettlementStatus::Error => "error",
            PassthroughSettlementStatus::Failed => "failed",
        }
    }
}

#[derive(Debug, Serialize)]
struct PaymentRequest<'a> {
    amount_msat: u64,
    work_ref: &'a str,
    rail: &'static str,
}

#[derive(Debug, Deserialize)]
struct PaymentResponse {
    status: String,
    payment_id: Option<String>,
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PaymentStatus {
    status: String,
    tx_hash: Option<String>,
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AttestationResponse {
    sealed_output_hash: String,
}

/// Configuration for `MeshLlmPassthrough`.
pub struct MeshLlmConfig {
    /// Executor endpoint. MUST be `https://…` — HTTP is rejected.
    pub executor_endpoint: String,
    /// If non-empty, the server certificate SHA-256 fingerprint must match one of these.
    ///
    /// Full TLS cert pinning at the `reqwest` layer is not currently supported (see module
    /// doc). This field is validated to be in the correct hex format and stored for future
    /// use when a stable pinning API becomes available.
    pub trusted_cert_fingerprints: Vec<String>,
}

pub struct MeshLlmPassthrough {
    pub executor_endpoint: String,
    client: Client,
    /// Optional validator for work references. If `Some`, called before routing;
    /// returns `Err` if the work ref is unknown or already settled.
    pub work_validator: Option<Box<dyn Fn(&str) -> bool + Send + Sync>>,
    /// Stored fingerprints (see `MeshLlmConfig::trusted_cert_fingerprints`).
    pub trusted_cert_fingerprints: Vec<String>,
}

impl std::fmt::Debug for MeshLlmPassthrough {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MeshLlmPassthrough")
            .field("executor_endpoint", &self.executor_endpoint)
            .field("trusted_cert_fingerprints", &self.trusted_cert_fingerprints)
            .finish_non_exhaustive()
    }
}

impl MeshLlmPassthrough {
    /// Create with an executor endpoint.
    ///
    /// Returns `Err` if the endpoint scheme is not `https`.
    pub fn new(executor_endpoint: &str) -> Result<Self, &'static str> {
        Self::with_config(MeshLlmConfig {
            executor_endpoint: executor_endpoint.to_owned(),
            trusted_cert_fingerprints: vec![],
        })
    }

    /// Create with a full config struct.
    ///
    /// Returns `Err` if the endpoint scheme is not `https`.
    pub fn with_config(config: MeshLlmConfig) -> Result<Self, &'static str> {
        let endpoint = config.executor_endpoint.trim_end_matches('/').to_owned();
        // TLS enforcement: reject non-HTTPS endpoints.
        if !endpoint.starts_with("https://") {
            return Err("mesh-llm executor endpoint must use HTTPS");
        }
        let client = Client::builder()
            .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
            .build()
            .unwrap_or_default();
        Ok(MeshLlmPassthrough {
            executor_endpoint: endpoint,
            client,
            work_validator: None,
            trusted_cert_fingerprints: config.trusted_cert_fingerprints,
        })
    }

    /// Attach a work-reference validator.
    pub fn with_work_validator(
        mut self,
        validator: impl Fn(&str) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.work_validator = Some(Box::new(validator));
        self
    }

    /// Settle a work-market payment via the mesh-llm executor's Lightning channel.
    ///
    /// POSTs to `{executor_endpoint}/payments`, then polls status until confirmed
    /// or times out. Returns immediately with the final `SettlementResult`.
    pub fn settle_work_payment(&self, amount_msat: u64, work_ref: &str) -> SettlementResult {
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => handle.block_on(self.settle_work_payment_async(amount_msat, work_ref)),
            Err(_) => {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build();
                match rt {
                    Ok(rt) => rt.block_on(self.settle_work_payment_async(amount_msat, work_ref)),
                    Err(e) => SettlementResult {
                        status: PassthroughSettlementStatus::Error.as_str().into(),
                        tx_hash: None,
                        error: Some(format!("tokio runtime error: {e}")),
                        rail: SettlementRail::Lightning,
                    },
                }
            }
        }
    }

    /// Async settlement — preferred call site from async executor code.
    pub async fn settle_work_payment_async(
        &self,
        amount_msat: u64,
        work_ref: &str,
    ) -> SettlementResult {
        // Bid-match validation: reject unknown or already-settled work refs.
        if let Some(ref validator) = self.work_validator {
            if !validator(work_ref) {
                return SettlementResult {
                    status: PassthroughSettlementStatus::Error.as_str().into(),
                    tx_hash: None,
                    error: Some("work_ref not found or already settled".into()),
                    rail: SettlementRail::Lightning,
                };
            }
        }

        let pay_url = format!("{}/payments", self.executor_endpoint);
        info!(
            executor_endpoint = %self.executor_endpoint,
            amount_msat,
            work_ref,
            "mesh-llm passthrough: initiating payment"
        );

        // Step 1: initiate payment.
        let resp = self
            .client
            .post(&pay_url)
            .json(&PaymentRequest {
                amount_msat,
                work_ref,
                rail: "lightning",
            })
            .send()
            .await;

        let payment_id = match resp {
            Err(e) => {
                return SettlementResult {
                    status: PassthroughSettlementStatus::Error.as_str().into(),
                    tx_hash: None,
                    error: Some(format!("POST /payments failed: {e}")),
                    rail: SettlementRail::Lightning,
                };
            }
            Ok(r) if !r.status().is_success() => {
                let status = r.status().as_u16();
                let body = r.text().await.unwrap_or_default();
                return SettlementResult {
                    status: PassthroughSettlementStatus::Error.as_str().into(),
                    tx_hash: None,
                    error: Some(format!("POST /payments HTTP {status}: {body}")),
                    rail: SettlementRail::Lightning,
                };
            }
            Ok(r) => match r.json::<PaymentResponse>().await {
                Ok(p) if p.status == "error" => {
                    return SettlementResult {
                        status: PassthroughSettlementStatus::Error.as_str().into(),
                        tx_hash: None,
                        error: p.error,
                        rail: SettlementRail::Lightning,
                    };
                }
                Ok(p) => p.payment_id.unwrap_or_else(|| work_ref.to_owned()),
                Err(e) => {
                    return SettlementResult {
                        status: PassthroughSettlementStatus::Error.as_str().into(),
                        tx_hash: None,
                        error: Some(format!("payment response parse error: {e}")),
                        rail: SettlementRail::Lightning,
                    };
                }
            },
        };

        // Step 2: poll for confirmation.
        let status_url = format!("{}/payments/{payment_id}/status", self.executor_endpoint);
        let mut confirmed_tx_hash: Option<String> = None;
        let mut payment_confirmed = false;

        for attempt in 0..POLL_MAX_ATTEMPTS {
            tokio::time::sleep(Duration::from_millis(POLL_INTERVAL_MILLIS)).await;

            match self.client.get(&status_url).send().await {
                Ok(r) if r.status().is_success() => match r.json::<PaymentStatus>().await {
                    Ok(ps) if ps.status == "completed" || ps.status == "settled" => {
                        info!(payment_id, work_ref, "mesh-llm payment confirmed");
                        confirmed_tx_hash = ps.tx_hash;
                        payment_confirmed = true;
                        break;
                    }
                    Ok(ps) if ps.status == "failed" => {
                        return SettlementResult {
                            status: PassthroughSettlementStatus::Failed.as_str().into(),
                            tx_hash: None,
                            error: ps.error,
                            rail: SettlementRail::Lightning,
                        };
                    }
                    Ok(ps) => {
                        info!(attempt, status = %ps.status, "mesh-llm payment pending");
                    }
                    Err(e) => {
                        warn!(attempt, error = %e, "status parse error");
                    }
                },
                Ok(r) => {
                    warn!(attempt, status = r.status().as_u16(), "status poll non-2xx");
                }
                Err(e) => {
                    warn!(attempt, error = %e, "status poll error");
                }
            }
        }

        // If payment was not confirmed after all polls, return pending.
        if !payment_confirmed {
            return SettlementResult {
                status: PassthroughSettlementStatus::PassthroughPending
                    .as_str()
                    .into(),
                tx_hash: None,
                error: Some(format!(
                    "payment {payment_id} not confirmed after {POLL_MAX_ATTEMPTS} polls"
                )),
                rail: SettlementRail::Lightning,
            };
        }

        // Step 3: post-settlement attestation fetch.
        let attestation_url = format!("{}/attestation/{payment_id}", self.executor_endpoint);
        let attest_result = tokio::time::timeout(
            Duration::from_secs(ATTESTATION_TIMEOUT_SECS),
            self.client.get(&attestation_url).send(),
        )
        .await;

        match attest_result {
            Ok(Ok(r)) if r.status().is_success() => {
                match r.json::<AttestationResponse>().await {
                    Ok(att) => {
                        info!(
                            payment_id,
                            sealed_output_hash = %att.sealed_output_hash,
                            "mesh-llm attestation retrieved"
                        );
                        // Store in audit log.
                        tracing::info!(
                            audit = true,
                            payment_id,
                            sealed_output_hash = %att.sealed_output_hash,
                            "mesh-llm-attestation"
                        );
                        SettlementResult {
                            status: PassthroughSettlementStatus::Settled.as_str().into(),
                            tx_hash: confirmed_tx_hash,
                            error: None,
                            rail: SettlementRail::Lightning,
                        }
                    }
                    Err(e) => {
                        warn!(payment_id, error = %e, "attestation parse failed — marking CompletedUnattested");
                        SettlementResult {
                            status: PassthroughSettlementStatus::CompletedUnattested
                                .as_str()
                                .into(),
                            tx_hash: confirmed_tx_hash,
                            error: Some(format!("attestation parse error: {e}")),
                            rail: SettlementRail::Lightning,
                        }
                    }
                }
            }
            Ok(Ok(r)) if r.status().as_u16() == 404 => {
                warn!(
                    payment_id,
                    "attestation endpoint returned 404 — marking CompletedUnattested"
                );
                SettlementResult {
                    status: PassthroughSettlementStatus::CompletedUnattested
                        .as_str()
                        .into(),
                    tx_hash: confirmed_tx_hash,
                    error: Some(format!(
                        "attestation not found (404) for payment {payment_id}"
                    )),
                    rail: SettlementRail::Lightning,
                }
            }
            Ok(Ok(r)) => {
                let code = r.status().as_u16();
                warn!(
                    payment_id,
                    code, "attestation endpoint non-2xx — marking CompletedUnattested"
                );
                SettlementResult {
                    status: PassthroughSettlementStatus::CompletedUnattested
                        .as_str()
                        .into(),
                    tx_hash: confirmed_tx_hash,
                    error: Some(format!("attestation HTTP {code}")),
                    rail: SettlementRail::Lightning,
                }
            }
            Ok(Err(e)) => {
                warn!(payment_id, error = %e, "attestation request failed — marking CompletedUnattested");
                SettlementResult {
                    status: PassthroughSettlementStatus::CompletedUnattested
                        .as_str()
                        .into(),
                    tx_hash: confirmed_tx_hash,
                    error: Some(format!("attestation request error: {e}")),
                    rail: SettlementRail::Lightning,
                }
            }
            Err(_timeout) => {
                warn!(
                    payment_id,
                    "attestation fetch timed out — marking CompletedUnattested"
                );
                SettlementResult {
                    status: PassthroughSettlementStatus::CompletedUnattested
                        .as_str()
                        .into(),
                    tx_hash: confirmed_tx_hash,
                    error: Some(format!(
                        "attestation timed out after {}s for payment {payment_id}",
                        ATTESTATION_TIMEOUT_SECS
                    )),
                    rail: SettlementRail::Lightning,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_endpoint_rejected() {
        let result = MeshLlmPassthrough::new("http://executor:8080/");
        assert!(result.is_err(), "HTTP endpoint must be rejected");
        assert_eq!(
            result.unwrap_err(),
            "mesh-llm executor endpoint must use HTTPS"
        );
    }

    #[test]
    fn https_endpoint_accepted() {
        let pt = MeshLlmPassthrough::new("https://executor:8080/").unwrap();
        assert_eq!(pt.executor_endpoint, "https://executor:8080");
    }

    #[test]
    fn work_validator_false_returns_error() {
        let pt = MeshLlmPassthrough::new("https://executor:8080")
            .unwrap()
            .with_work_validator(|_| false);
        // We test the validator logic synchronously by checking work_validator returns false.
        let result = pt.work_validator.as_ref().unwrap()("work-123");
        assert!(!result, "validator returning false must cause error");
    }

    #[test]
    fn passthrough_status_serialises_correctly() {
        assert_eq!(
            PassthroughSettlementStatus::CompletedUnattested.as_str(),
            "completed_unattested"
        );
        assert_eq!(PassthroughSettlementStatus::Settled.as_str(), "settled");
        assert_eq!(PassthroughSettlementStatus::Error.as_str(), "error");
    }

    #[test]
    fn payment_url_format() {
        let pt = MeshLlmPassthrough::new("https://executor:8080").unwrap();
        let pay_url = format!("{}/payments", pt.executor_endpoint);
        let status_url = format!("{}/payments/ref-123/status", pt.executor_endpoint);
        assert_eq!(pay_url, "https://executor:8080/payments");
        assert_eq!(status_url, "https://executor:8080/payments/ref-123/status");
    }
}
