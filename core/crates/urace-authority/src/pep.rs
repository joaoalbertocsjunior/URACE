//! PEP — Policy Enforcement Point.
//!
//! Each `EnforcementPoint` implementation wraps `AuthorizationPipeline::evaluate`
//! and translates the decision into a domain-appropriate error.
//!
//! All enforcement points call `pipeline.evaluate()` and return `Ok(())` only on
//! `Allow`; `Deny` and `Escalate` both produce `Err(AuthorizationError)`.

use crate::pdp::{AuthorizationDecision, AuthorizationPipeline, AuthorizationRequest};

// ── Error ─────────────────────────────────────────────────────────────────────

/// Error returned when an enforcement point denies or escalates a request.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AuthorizationError {
    #[error("denied: {0}")]
    Denied(String),
    #[error("escalation required: {0}")]
    EscalationRequired(String),
}

// ── EnforcementPoint trait ────────────────────────────────────────────────────

/// Trait for enforcement points that gate an `AuthorizationRequest`.
///
/// Implementations must call `AuthorizationPipeline::evaluate` and enforce
/// the resulting decision — `Allow` → `Ok(())`, anything else → `Err`.
pub trait EnforcementPoint {
    /// Enforce the authorization decision for `req`.
    ///
    /// Returns `Ok(())` when the request is allowed.
    /// Returns `Err(AuthorizationError)` when denied or escalation is required.
    fn enforce(&self, req: &AuthorizationRequest) -> Result<(), AuthorizationError>;
}

// ── Helper: decision → Result ─────────────────────────────────────────────────

fn decision_to_result(decision: AuthorizationDecision) -> Result<(), AuthorizationError> {
    match decision {
        AuthorizationDecision::Allow => Ok(()),
        // H1 freshness is enforced by the pipeline before this point via
        // is_allow_fresh(now_epoch); by the time PEP sees AllowBounded the
        // epoch window has already been checked, so it maps to Ok(()).
        AuthorizationDecision::AllowBounded { .. } => Ok(()),
        AuthorizationDecision::Deny(reason) => Err(AuthorizationError::Denied(reason)),
        AuthorizationDecision::Escalate(reason) => Err(AuthorizationError::EscalationRequired(reason)),
    }
}

// ── CliEnforcementPoint ───────────────────────────────────────────────────────

/// Enforcement point for CLI command invocations.
pub struct CliEnforcementPoint {
    pipeline: AuthorizationPipeline,
}

impl CliEnforcementPoint {
    pub fn new(pipeline: AuthorizationPipeline) -> Self {
        CliEnforcementPoint { pipeline }
    }
}

impl EnforcementPoint for CliEnforcementPoint {
    fn enforce(&self, req: &AuthorizationRequest) -> Result<(), AuthorizationError> {
        decision_to_result(self.pipeline.evaluate(req))
    }
}

// ── HttpApiEnforcementPoint ───────────────────────────────────────────────────

/// Enforcement point for HTTP API route handlers.
pub struct HttpApiEnforcementPoint {
    pipeline: AuthorizationPipeline,
}

impl HttpApiEnforcementPoint {
    pub fn new(pipeline: AuthorizationPipeline) -> Self {
        HttpApiEnforcementPoint { pipeline }
    }
}

impl EnforcementPoint for HttpApiEnforcementPoint {
    fn enforce(&self, req: &AuthorizationRequest) -> Result<(), AuthorizationError> {
        decision_to_result(self.pipeline.evaluate(req))
    }
}

// ── P2PEnforcementPoint ───────────────────────────────────────────────────────

/// Enforcement point for P2P peer messages.
pub struct P2PEnforcementPoint {
    pipeline: AuthorizationPipeline,
}

impl P2PEnforcementPoint {
    pub fn new(pipeline: AuthorizationPipeline) -> Self {
        P2PEnforcementPoint { pipeline }
    }
}

impl EnforcementPoint for P2PEnforcementPoint {
    fn enforce(&self, req: &AuthorizationRequest) -> Result<(), AuthorizationError> {
        decision_to_result(self.pipeline.evaluate(req))
    }
}

// ── EconomicLedgerEnforcementPoint ────────────────────────────────────────────

/// Enforcement point for economic ledger operations (mints, transfers, borrows).
pub struct EconomicLedgerEnforcementPoint {
    pipeline: AuthorizationPipeline,
}

impl EconomicLedgerEnforcementPoint {
    pub fn new(pipeline: AuthorizationPipeline) -> Self {
        EconomicLedgerEnforcementPoint { pipeline }
    }
}

impl EnforcementPoint for EconomicLedgerEnforcementPoint {
    fn enforce(&self, req: &AuthorizationRequest) -> Result<(), AuthorizationError> {
        decision_to_result(self.pipeline.evaluate(req))
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdp::{AuthorityRef, Operation, PipelineConfig, PrincipalId, Resource};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn fresh_req() -> AuthorizationRequest {
        AuthorizationRequest {
            principal_id: PrincipalId("peer-bob".to_owned()),
            operation: Operation("write".to_owned()),
            resource: Resource("ledger/mint".to_owned()),
            authority_ref: AuthorityRef("chain:genesis".to_owned()),
            nonce: [1u8; 16],
            timestamp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
            delegation_ref: None,
            grant_epoch: None,
        }
    }

    #[test]
    fn cli_pep_allows_valid_request() {
        let pipeline = AuthorizationPipeline::permissive();
        let pep = CliEnforcementPoint::new(pipeline);
        assert!(pep.enforce(&fresh_req()).is_ok());
    }

    #[test]
    fn http_pep_denies_missing_authority() {
        let pipeline = AuthorizationPipeline::permissive();
        let pep = HttpApiEnforcementPoint::new(pipeline);
        let mut req = fresh_req();
        req.authority_ref = AuthorityRef("".to_owned());
        let result = pep.enforce(&req);
        assert!(
            matches!(result, Err(AuthorizationError::Denied(_))),
            "missing authority must be denied: {result:?}"
        );
    }

    #[test]
    fn p2p_pep_denies_self_authorization() {
        let root = PrincipalId("root".to_owned());
        let config = PipelineConfig {
            root_authority_id: root.clone(),
            allowed_scopes: vec!["*".to_owned()],
            ..PipelineConfig::default()
        };
        let pipeline = AuthorizationPipeline::new(config);
        let pep = P2PEnforcementPoint::new(pipeline);
        let mut req = fresh_req();
        req.principal_id = root;
        let result = pep.enforce(&req);
        assert!(
            matches!(result, Err(AuthorizationError::Denied(_))),
            "self-authorization must be denied: {result:?}"
        );
    }

    #[test]
    fn economic_ledger_pep_denies_expired_grant() {
        let config = PipelineConfig {
            max_grant_lifetime_secs: 0,
            allowed_scopes: vec!["*".to_owned()],
            ..PipelineConfig::default()
        };
        let pipeline = AuthorizationPipeline::new(config);
        let pep = EconomicLedgerEnforcementPoint::new(pipeline);
        let mut req = fresh_req();
        req.timestamp = 1_000; // very old
        let result = pep.enforce(&req);
        assert!(
            matches!(result, Err(AuthorizationError::Denied(_))),
            "expired grant must be denied: {result:?}"
        );
    }

    #[test]
    fn all_enforcement_points_allow_valid_request() {
        let req = fresh_req();

        let cli = CliEnforcementPoint::new(AuthorizationPipeline::permissive());
        let http = HttpApiEnforcementPoint::new(AuthorizationPipeline::permissive());
        let p2p = P2PEnforcementPoint::new(AuthorizationPipeline::permissive());
        let eco = EconomicLedgerEnforcementPoint::new(AuthorizationPipeline::permissive());

        assert!(cli.enforce(&req).is_ok(), "CLI PEP must allow valid request");
        assert!(http.enforce(&req).is_ok(), "HTTP PEP must allow valid request");
        assert!(p2p.enforce(&req).is_ok(), "P2P PEP must allow valid request");
        assert!(eco.enforce(&req).is_ok(), "Economic PEP must allow valid request");
    }
}
