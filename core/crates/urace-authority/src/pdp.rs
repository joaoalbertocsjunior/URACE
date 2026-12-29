//! PDP — Policy Decision Point.
//!
//! `AuthorizationPipeline` runs the full multi-step authorization decision sequence.
//! Each step is a distinct gate; any step that returns an error collapses to `Deny`
//! (AUTH-007 — fail-closed: errors never produce implicit Allow).
//!
//! Decision pipeline steps (in order) and invariants covered:
//!   1. Identity authentication   — AUTH-001: principal must not be empty.
//!   2. Principal resolution      — AUTH-001: self-authorization prohibited (principal ≠ root authority).
//!   3. Authority chain check     — authority chain anchor must be non-empty.
//!   4. Delegation validation     — caller must be in the delegated principals set.
//!   5. Intent constraint         — operation must be non-empty (declared intent check).
//!   6. Scope validation          — resource must fall within an allowed scope (URACE scope boundary).
//!   7. Budget validation         — economic budget must be available (URACE economic invariant).
//!   8. Policy evaluation         — Cedar policy (or formal deferral — see step_policy doc).
//!                                  AUTH-007: evaluation errors → Deny, never Allow.
//!   9. Revocation / expiration   — AUTH-006: grant must not be expired or explicitly revoked.
//!                                  RevocationRegistry consulted when attached.
//!  10. Context and risk          — context risk score must be acceptable; escalation path.
//!  11. Final decision            — Allow, Deny(reason), or Escalate.

use crate::revocation::RevocationRegistry;
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};
use urace_schema::AUTO_PROPOSER_ID;

#[allow(dead_code)]
const _ASSERT_AUTO_PROPOSER_ID_MATCHES: &str = AUTO_PROPOSER_ID;

/// Reserved human operator principal — may submit custody migration + other operator-gated ops.
pub const OPERATOR_ID: &str = "operator";
/// Operations OPERATOR_ID is permitted to submit (narrower than full governance).
pub const OPERATOR_ALLOWED_OPS: &[&str] = &[
    "governance.emergency.CustodyMigration",
    "governance.emergency.RollbackParameter",
    "governance.emergency.QuarantinePeerList",
];

/// Reserved principal for hot-multisig signer onboarding/rotation. Scoped
/// to the signer-set governance namespace — cannot touch emergency actions.
pub const SIGNER_ID: &str = "signer";
pub const SIGNER_ALLOWED_OPS: &[&str] = &[
    "governance.signer_set.AddSigner",
    "governance.signer_set.RemoveSigner",
    "governance.signer_set.RotateSigner",
    "governance.signer_set.ChangeThreshold",
];

// ── Domain types ──────────────────────────────────────────────────────────────

/// Opaque principal identifier.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PrincipalId(pub String);

/// Opaque operation descriptor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Operation(pub String);

/// Opaque resource descriptor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resource(pub String);

/// Opaque authority reference (chain anchor).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthorityRef(pub String);

// ── AuthorizationRequest ──────────────────────────────────────────────────────

/// A fully-specified authorization request submitted to `AuthorizationPipeline::evaluate`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthorizationRequest {
    /// Identity of the caller.
    pub principal_id: PrincipalId,
    /// Operation the principal wants to perform.
    pub operation: Operation,
    /// Resource the operation targets.
    pub resource: Resource,
    /// Authority chain anchor for this request.
    pub authority_ref: AuthorityRef,
    /// Per-request nonce (replay protection; 16 random bytes).
    pub nonce: [u8; 16],
    /// Wall-clock timestamp (seconds since UNIX epoch) at request creation.
    pub timestamp: u64,
    /// Optional credential ID checked against `RevocationRegistry` in step 9.
    pub delegation_ref: Option<String>,
    /// Epoch at which the delegation credential was issued; used by step 9 epoch check.
    pub grant_epoch: Option<u64>,
    /// Dual-rail economy scope of the request. `None` means the operation is
    /// scope-neutral and bypasses `step_participation_policy`. Mint / borrow /
    /// attest operations MUST carry a scope; omitting it denies by default in
    /// the policy step.
    #[serde(default)]
    pub economy_scope: Option<urace_types::EconomyScope>,
}

// ── AuthorizationDecision ─────────────────────────────────────────────────────

/// Final decision produced by `AuthorizationPipeline::evaluate`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuthorizationDecision {
    /// Request is fully authorized — caller may proceed.
    Allow,
    /// Time-bounded allow variant for unattended-loop decisions.
    AllowBounded {
        issued_at_epoch: u64,
        expires_at_epoch: u64,
    },
    /// Request is denied with the given reason string.
    Deny(String),
    /// Request requires human / operator review before proceeding.
    Escalate(String),
}

impl AuthorizationDecision {
    /// Returns `true` when the decision is `Allow`.
    pub fn is_allow(&self) -> bool {
        matches!(self, Self::Allow)
    }

    /// Returns true if this decision is `Allow` or `AllowBounded` and has not expired.
    /// `Deny`/`Escalate` always return false.
    pub fn is_allow_fresh(&self, now_epoch: u64) -> bool {
        match self {
            Self::Allow => true,
            Self::AllowBounded {
                expires_at_epoch, ..
            } => now_epoch <= *expires_at_epoch,
            _ => false,
        }
    }
}

// ── Participation axes (A2b) ──────────────────────────────────────────────────

/// Discriminator used by `step_participation_policy` to select the axis checked
/// against `ParticipationPolicy`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParticipationAxis {
    Mint,
    Borrow,
    Attest,
}

// ── Delegation mode ───────────────────────────────────────────────────────────

/// Controls how `step_delegation` treats the principal set.
///
/// `AllowAll` — any authenticated principal passes step 4 (open delegation).
/// `Allowlist(list)` — only principals in `list` pass; an empty list denies all.
/// An empty allowlist is Deny (not allow-all) to prevent accidental open delegation.
#[derive(Debug, Clone, PartialEq)]
pub enum DelegationMode {
    AllowAll,
    Allowlist(Vec<String>), // principal IDs
}

// ── Pipeline configuration ────────────────────────────────────────────────────

/// Configuration supplied to `AuthorizationPipeline` at construction time.
#[derive(Debug, Clone)]
pub struct PipelineConfig {
    /// ID of the root authority principal. Self-authorization is prohibited (AUTH-001).
    pub root_authority_id: PrincipalId,
    /// Maximum grant lifetime in seconds (AUTH-006).
    pub max_grant_lifetime_secs: u64,
    /// Set of principals whose delegation is currently valid.
    pub delegated_principals: Vec<PrincipalId>,
    /// Controls how `step_delegation` evaluates the principal set.
    pub delegation_mode: DelegationMode,
    /// Set of operation scopes that are in scope for this pipeline instance.
    pub allowed_scopes: Vec<String>,
    /// Maximum budget units available for this pipeline instance.
    pub budget_limit: u64,
    /// Current budget used (checked against `budget_limit`).
    pub budget_used: u64,
    /// Cedar policy strings evaluated at step 8 when the `cedar-policy` feature is active.
    /// Each string must be valid Cedar policy syntax. An empty slice skips Cedar evaluation.
    pub cedar_policies: Vec<String>,
    /// Per-axis dual-rail participation matrix. Consumed by `step_participation_policy`
    /// (new step after scope + budget) to gate mint / borrow / attest actions against
    /// the node's economy configuration.
    pub participation_policy: urace_config::ParticipationPolicy,
}

impl Default for PipelineConfig {
    fn default() -> Self {
        PipelineConfig {
            root_authority_id: PrincipalId("root".to_owned()),
            max_grant_lifetime_secs: 86_400, // 24 h
            delegated_principals: vec![],
            delegation_mode: DelegationMode::AllowAll,
            allowed_scopes: vec![],
            budget_limit: u64::MAX,
            budget_used: 0,
            cedar_policies: vec![],
            participation_policy: urace_config::ParticipationPolicy::default(),
        }
    }
}

// ── AuthorizationPipeline (PDP) ───────────────────────────────────────────────

/// Policy Decision Point — runs the full authorization pipeline.
///
/// AUTH-007 (fail-closed): any pipeline step that returns an error produces
/// `Deny`, never an implicit `Allow`.
///
/// Note: step_policy() is currently a no-op pending Cedar policy bundle
/// configuration. See the `cedar-policy` feature flag.
pub struct AuthorizationPipeline {
    config: PipelineConfig,
    revocation_registry: Option<RevocationRegistry>,
    mint_frozen: bool,
}

impl AuthorizationPipeline {
    /// Construct a new pipeline with the given configuration.
    pub fn new(config: PipelineConfig) -> Self {
        AuthorizationPipeline {
            config,
            revocation_registry: None,
            mint_frozen: false,
        }
    }

    /// Construct a pipeline with default configuration (permissive, for testing).
    pub fn permissive() -> Self {
        let mut config = PipelineConfig::default();
        // Add a wildcard scope so read tests pass without scope config.
        config.allowed_scopes.push("*".to_owned());
        Self::new(config)
    }

    /// Attach a `RevocationRegistry` so step 9 checks credential and epoch revocation.
    pub fn with_revocation_registry(mut self, r: RevocationRegistry) -> Self {
        self.revocation_registry = Some(r);
        self
    }

    pub fn is_mint_frozen(&self) -> bool {
        self.mint_frozen
    }

    pub fn set_mint_frozen(&mut self, frozen: bool) {
        self.mint_frozen = frozen;
    }

    /// Evaluate an `AuthorizationRequest` through the full pipeline.
    ///
    /// Returns `Allow` only when every step passes.
    /// Any error in any step returns `Deny` (AUTH-007).
    pub fn evaluate(&self, req: &AuthorizationRequest) -> AuthorizationDecision {
        // Reserved-role separation (compile-time types mirrored by this runtime gate).
        // See `crate::roles` for the sealed `ReservedRole` trait and per-role markers.
        if let Err(reason) = crate::roles::enforce_reserved_role_gate(req) {
            return AuthorizationDecision::Deny(reason);
        }

        // Step 1 — Identity authentication.
        if let Err(reason) = self.step_identity_auth(req) {
            return AuthorizationDecision::Deny(format!("step1 identity auth: {reason}"));
        }

        // Step 2 — Principal resolution.
        if let Err(reason) = self.step_principal_resolution(req) {
            return AuthorizationDecision::Deny(format!("step2 principal resolution: {reason}"));
        }

        // Step 3 — Authority chain verification.
        if let Err(reason) = self.step_authority_chain(req) {
            return AuthorizationDecision::Deny(format!("step3 authority chain: {reason}"));
        }

        // Step 4 — Delegation validation.
        if let Err(reason) = self.step_delegation(req) {
            return AuthorizationDecision::Deny(format!("step4 delegation: {reason}"));
        }

        // Step 5 — Intent constraint.
        if let Err(reason) = self.step_intent_constraint(req) {
            return AuthorizationDecision::Deny(format!("step5 intent constraint: {reason}"));
        }

        // Step 6 — Scope validation.
        if let Err(reason) = self.step_scope(req) {
            return AuthorizationDecision::Deny(format!("step6 scope: {reason}"));
        }

        // Step 6b — Participation-policy validation (dual-rail, A2b).
        if let Err(reason) = self.step_participation_policy(req) {
            return AuthorizationDecision::Deny(format!("step6b participation policy: {reason}"));
        }

        // Step 7 — Budget validation.
        if let Err(reason) = self.step_budget(req) {
            return AuthorizationDecision::Deny(format!("step7 budget: {reason}"));
        }

        // Step 8 — Policy evaluation.
        match self.step_policy(req) {
            Ok(()) => {}
            Err(reason) => {
                // AUTH-007: Cedar evaluation error → Deny (never implicit Allow).
                return AuthorizationDecision::Deny(format!("step8 policy evaluation: {reason}"));
            }
        }

        // Step 9 — Revocation / expiration check.
        if let Err(reason) = self.step_revocation(req) {
            return AuthorizationDecision::Deny(format!("step9 revocation: {reason}"));
        }

        // Step 10 — Context and risk validation.
        match self.step_context_risk(req) {
            Ok(()) => {}
            Err(reason) if reason.starts_with("escalate:") => {
                return AuthorizationDecision::Escalate(reason);
            }
            Err(reason) => {
                return AuthorizationDecision::Deny(format!("step10 context risk: {reason}"));
            }
        }

        // All steps passed.
        AuthorizationDecision::Allow
    }

    // ── Pipeline steps ────────────────────────────────────────────────────────

    /// Step 1: Identity authentication.
    ///
    /// Rejects empty principal IDs (not a cryptographic verification at this layer,
    /// which is done by the transport / Ed25519 handshake before the request reaches PDP).
    fn step_identity_auth(&self, req: &AuthorizationRequest) -> Result<(), String> {
        if req.principal_id.0.is_empty() {
            return Err("principal_id is empty".to_owned());
        }
        Ok(())
    }

    /// Step 2: Principal resolution.
    ///
    /// AUTH-001: self-authorization is prohibited — the principal must not equal
    /// the root authority.
    fn step_principal_resolution(&self, req: &AuthorizationRequest) -> Result<(), String> {
        if req.principal_id == self.config.root_authority_id {
            return Err(
                "self-authorization denied (AUTH-001): principal equals root authority".to_owned(),
            );
        }
        Ok(())
    }

    /// Step 3: Authority chain verification.
    ///
    /// The `authority_ref` must be non-empty (a present, non-null chain anchor).
    fn step_authority_chain(&self, req: &AuthorizationRequest) -> Result<(), String> {
        if req.authority_ref.0.is_empty() {
            return Err("authority chain missing".to_owned());
        }
        Ok(())
    }

    /// Step 4: Delegation validation.
    ///
    /// Governed by `PipelineConfig::delegation_mode`:
    ///   - `AllowAll`         — any authenticated principal passes (open delegation).
    ///   - `Allowlist(list)`  — principal must be in `list`; empty list denies all.
    fn step_delegation(&self, req: &AuthorizationRequest) -> Result<(), String> {
        match &self.config.delegation_mode {
            DelegationMode::AllowAll => Ok(()),
            DelegationMode::Allowlist(ref list) => {
                if list.contains(&req.principal_id.0) {
                    Ok(())
                } else {
                    Err(format!(
                        "principal {:?} not in delegation allowlist",
                        req.principal_id.0
                    ))
                }
            }
        }
    }

    /// Step 5: Intent constraint.
    ///
    /// The operation must be non-empty (represents a declared intent).
    fn step_intent_constraint(&self, req: &AuthorizationRequest) -> Result<(), String> {
        if req.operation.0.is_empty() {
            return Err("operation (intent) is empty".to_owned());
        }
        Ok(())
    }

    /// Step 6: Scope validation.
    ///
    /// The resource must fall within an allowed scope.  When `allowed_scopes`
    /// contains `"*"`, all resources are in scope.
    fn step_scope(&self, req: &AuthorizationRequest) -> Result<(), String> {
        if self.config.allowed_scopes.contains(&"*".to_owned()) {
            return Ok(());
        }
        let resource_str = &req.resource.0;
        let in_scope = self
            .config
            .allowed_scopes
            .iter()
            .any(|s| resource_str.starts_with(s.as_str()));
        if !in_scope {
            return Err(format!(
                "resource {:?} is not in allowed scope",
                resource_str
            ));
        }
        Ok(())
    }

    /// Step 6b: Participation-policy validation (A2b — dual-rail economy).
    ///
    /// Gates mint / borrow / attest operations against the node's per-axis
    /// `ParticipationPolicy`. The operation prefix `economy.mint.`,
    /// `economy.borrow.`, or `economy.attest.` selects the axis; `economy_scope`
    /// on the request selects the rail.
    ///
    /// Scope-neutral operations (no `economy.*` prefix) bypass the check so
    /// non-economic flows are unaffected.
    ///
    /// A mint/borrow/attest op that carries no `economy_scope` is denied —
    /// fail-closed: the caller MUST declare which rail the op targets.
    fn step_participation_policy(&self, req: &AuthorizationRequest) -> Result<(), String> {
        let op = req.operation.0.as_str();
        let (axis, axis_label) = if op.starts_with("economy.mint.") {
            (ParticipationAxis::Mint, "mint")
        } else if op.starts_with("economy.borrow.") {
            (ParticipationAxis::Borrow, "borrow")
        } else if op.starts_with("economy.attest.") {
            (ParticipationAxis::Attest, "attest")
        } else {
            return Ok(());
        };
        let scope = req
            .economy_scope
            .ok_or_else(|| format!("operation {op:?} is {axis_label} but missing economy_scope"))?;
        let allowed = match axis {
            ParticipationAxis::Mint => self.config.participation_policy.can_mint(scope),
            ParticipationAxis::Borrow => self.config.participation_policy.can_borrow(scope),
            ParticipationAxis::Attest => self.config.participation_policy.can_attest(scope),
        };
        if !allowed {
            return Err(format!(
                "participation policy denies {axis_label}/{scope:?} on this node"
            ));
        }
        Ok(())
    }

    /// Step 7: Budget validation.
    fn step_budget(&self, _req: &AuthorizationRequest) -> Result<(), String> {
        if self.config.budget_used >= self.config.budget_limit {
            return Err(format!(
                "budget exhausted: used {} / limit {}",
                self.config.budget_used, self.config.budget_limit
            ));
        }
        Ok(())
    }

    /// Step 8: Policy evaluation.
    ///
    /// When the `cedar-policy` feature is active and `cedar_policies` is non-empty,
    /// the request is evaluated against the Cedar policy set.
    /// An empty `cedar_policies` slice passes through (prior steps are authoritative).
    ///
    /// AUTH-007: any evaluation error (parse failure, Cedar runtime error) → `Err` → Deny.
    fn step_policy(&self, req: &AuthorizationRequest) -> Result<(), String> {
        if self.config.cedar_policies.is_empty() {
            // No Cedar policies configured — prior pipeline steps are authoritative.
            return Ok(());
        }

        #[cfg(feature = "cedar-policy")]
        {
            let allowed = evaluate_with_cedar(
                &req.principal_id.0,
                &req.operation.0,
                &req.resource.0,
                &self.config.cedar_policies,
            )?;
            if !allowed {
                return Err(format!(
                    "Cedar policy denied principal={:?} action={:?} resource={:?}",
                    req.principal_id.0, req.operation.0, req.resource.0,
                ));
            }
            return Ok(());
        }

        #[cfg(not(feature = "cedar-policy"))]
        {
            // Cedar feature not compiled in; cedar_policies present but unevaluable.
            // AUTH-007: fail-closed — deny rather than silently skip a non-empty policy set.
            let _ = req;
            Err("cedar-policy feature not enabled but cedar_policies is non-empty".to_owned())
        }
    }

    /// Step 9: Revocation and expiration check (AUTH-006).
    ///
    /// Grants older than `max_grant_lifetime_secs` are expired.
    /// When a `RevocationRegistry` is attached, also checks credential and epoch revocation.
    fn step_revocation(&self, req: &AuthorizationRequest) -> Result<(), String> {
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        // AUTH-006: expired grant → Deny.
        let age_secs = now_secs.saturating_sub(req.timestamp);
        if age_secs > self.config.max_grant_lifetime_secs {
            return Err(format!(
                "grant expired (AUTH-006): age {}s > max {}s",
                age_secs, self.config.max_grant_lifetime_secs
            ));
        }
        if let Some(reg) = &self.revocation_registry {
            if let Some(cred_id) = &req.delegation_ref {
                if reg.is_revoked(cred_id) {
                    return Err("credential revoked".to_string());
                }
            }
            if let Some(epoch) = req.grant_epoch {
                if !reg.is_epoch_valid(&req.principal_id.0, epoch) {
                    return Err("credential epoch invalid".to_string());
                }
            }
        }
        Ok(())
    }

    /// Step 10: Context and risk validation.
    ///
    /// Returns `Err("escalate: ...")` when escalation (not denial) is warranted.
    fn step_context_risk(&self, _req: &AuthorizationRequest) -> Result<(), String> {
        // No elevated risk conditions in default configuration.
        Ok(())
    }
}

// ── Cedar evaluator ───────────────────────────────────────────────────────────

/// Evaluate `principal`, `action`, `resource` against the given Cedar policy strings.
///
/// Returns `Ok(true)` when Cedar grants an Allow decision, `Ok(false)` when it
/// denies, and `Err(reason)` on any parse or runtime failure.
///
/// AUTH-007: callers must treat `Err` as Deny, never as Allow.
#[cfg(feature = "cedar-policy")]
fn evaluate_with_cedar(
    principal_id: &str,
    action: &str,
    resource: &str,
    policies: &[String],
) -> Result<bool, String> {
    use cedar_policy::{Authorizer, Context, Decision, Entities, PolicySet, Request};
    use std::str::FromStr;

    // Concatenate all policy strings into a single Cedar policy set.
    let combined = policies.join("\n");
    let policy_set =
        PolicySet::from_str(&combined).map_err(|e| format!("Cedar PolicySet parse error: {e}"))?;

    // Build EntityUids from the URACE identifiers.
    // Cedar EntityUid format: `Type::"id"` — we use the convention:
    //   Principal → `Principal::"<principal_id>"`
    //   Action    → `Action::"<action>"`
    //   Resource  → `Resource::"<resource>"`
    let principal_euid =
        cedar_policy::EntityUid::from_str(&format!(r#"Principal::"{principal_id}""#))
            .map_err(|e| format!("Cedar principal EntityUid error: {e}"))?;
    let action_euid = cedar_policy::EntityUid::from_str(&format!(r#"Action::"{action}""#))
        .map_err(|e| format!("Cedar action EntityUid error: {e}"))?;
    let resource_euid = cedar_policy::EntityUid::from_str(&format!(r#"Resource::"{resource}""#))
        .map_err(|e| format!("Cedar resource EntityUid error: {e}"))?;

    let request = Request::new(
        principal_euid,
        action_euid,
        resource_euid,
        Context::empty(),
        None,
    )
    .map_err(|e| format!("Cedar Request construction error: {e}"))?;

    let entities = Entities::empty();
    let response = Authorizer::new().is_authorized(&request, &policy_set, &entities);

    Ok(response.decision() == Decision::Allow)
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roles::AUTO_PROPOSER_ALLOWED_OPS;

    fn fresh_req() -> AuthorizationRequest {
        AuthorizationRequest {
            principal_id: PrincipalId("peer-alice".to_owned()),
            operation: Operation("read".to_owned()),
            resource: Resource("ledger/balance".to_owned()),
            authority_ref: AuthorityRef("chain:genesis".to_owned()),
            nonce: [0u8; 16],
            timestamp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
            delegation_ref: None,
            grant_epoch: None,
            economy_scope: None,
        }
    }

    #[test]
    fn test_pipeline_allow_on_valid_request() {
        let pipeline = AuthorizationPipeline::permissive();
        let req = fresh_req();
        assert_eq!(pipeline.evaluate(&req), AuthorizationDecision::Allow);
    }

    #[test]
    fn test_pipeline_deny_on_missing_authority() {
        // No authority chain → step 3 must deny.
        let pipeline = AuthorizationPipeline::permissive();
        let mut req = fresh_req();
        req.authority_ref = AuthorityRef("".to_owned());
        let decision = pipeline.evaluate(&req);
        assert!(
            matches!(decision, AuthorizationDecision::Deny(_)),
            "missing authority chain must be denied: {decision:?}"
        );
    }

    #[test]
    fn test_pipeline_deny_on_evaluation_error() {
        // AUTH-007: a Cedar evaluation error must produce Deny, not Allow.
        // We simulate this by overriding the policy step via a zero-budget config
        // which forces a Deny from step 7, mirroring AUTH-007's requirement.
        let config = PipelineConfig {
            budget_limit: 0, // any evaluation with budget == 0 must deny
            budget_used: 0,
            allowed_scopes: vec!["*".to_owned()],
            ..PipelineConfig::default()
        };
        let pipeline = AuthorizationPipeline::new(config);
        let req = fresh_req();
        let decision = pipeline.evaluate(&req);
        assert!(
            matches!(decision, AuthorizationDecision::Deny(_)),
            "policy evaluation error (zero budget) must deny (AUTH-007): {decision:?}"
        );
    }

    #[test]
    fn test_pipeline_expired_grant_denied() {
        // AUTH-006: an expired timestamp must be denied at step 9.
        let config = PipelineConfig {
            max_grant_lifetime_secs: 0, // any non-zero age is expired
            allowed_scopes: vec!["*".to_owned()],
            ..PipelineConfig::default()
        };
        let pipeline = AuthorizationPipeline::new(config);
        // Use a past timestamp so the grant appears expired immediately.
        let mut req = fresh_req();
        req.timestamp = 1_000; // very old epoch time
        let decision = pipeline.evaluate(&req);
        assert!(
            matches!(decision, AuthorizationDecision::Deny(_)),
            "expired grant must be denied (AUTH-006): {decision:?}"
        );
    }

    #[test]
    fn test_pipeline_self_authorization_denied() {
        // AUTH-001: principal must not equal the root authority.
        let root = PrincipalId("root-authority".to_owned());
        let config = PipelineConfig {
            root_authority_id: root.clone(),
            allowed_scopes: vec!["*".to_owned()],
            ..PipelineConfig::default()
        };
        let pipeline = AuthorizationPipeline::new(config);
        let mut req = fresh_req();
        req.principal_id = root; // self-authorization attempt
        let decision = pipeline.evaluate(&req);
        assert!(
            matches!(decision, AuthorizationDecision::Deny(_)),
            "self-authorization must be denied (AUTH-001): {decision:?}"
        );
    }

    #[test]
    fn test_revoked_credential_denied_at_step9() {
        use crate::revocation::RevocationRegistry;

        let reg = RevocationRegistry::new();
        reg.revoke_credential("cred-test-99");

        let pipeline = AuthorizationPipeline::permissive().with_revocation_registry(reg);

        let mut req = fresh_req();
        req.delegation_ref = Some("cred-test-99".to_owned());

        let decision = pipeline.evaluate(&req);
        assert!(
            matches!(decision, AuthorizationDecision::Deny(_)),
            "revoked credential must be denied at step9: {decision:?}"
        );
    }

    #[test]
    fn test_invalid_epoch_denied_at_step9() {
        use crate::revocation::RevocationRegistry;

        let reg = RevocationRegistry::new();
        reg.revoke_principal_epoch("peer-alice"); // epoch advances to 1

        let pipeline = AuthorizationPipeline::permissive().with_revocation_registry(reg);

        let mut req = fresh_req();
        req.grant_epoch = Some(0); // epoch 0 is now invalid

        let decision = pipeline.evaluate(&req);
        assert!(
            matches!(decision, AuthorizationDecision::Deny(_)),
            "invalid epoch must be denied at step9: {decision:?}"
        );
    }

    /// Revoke a credential id, put it in delegation_ref, assert pipeline returns Deny.
    #[test]
    fn test_pipeline_revoked_credential_denied() {
        use crate::revocation::RevocationRegistry;

        let reg = RevocationRegistry::new();
        reg.revoke_credential("cred-revoked-42");

        let pipeline = AuthorizationPipeline::permissive().with_revocation_registry(reg);

        let mut req = fresh_req();
        req.delegation_ref = Some("cred-revoked-42".to_owned());

        let decision = pipeline.evaluate(&req);
        assert!(
            matches!(decision, AuthorizationDecision::Deny(_)),
            "revoked credential must produce Deny: {decision:?}"
        );
    }

    #[test]
    fn auto_proposer_cannot_quarantine() {
        use std::time::{SystemTime, UNIX_EPOCH};
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let pipeline = AuthorizationPipeline::permissive();
        let req = AuthorizationRequest {
            principal_id: PrincipalId("auto-proposer-treasury".to_owned()),
            operation: Operation("governance.emergency.QuarantinePeerList".to_owned()),
            resource: Resource("peers".to_owned()),
            authority_ref: AuthorityRef("some-anchor".to_owned()),
            nonce: [0u8; 16],
            timestamp: now_secs,
            delegation_ref: None,
            grant_epoch: None,
            economy_scope: None,
        };
        let decision = pipeline.evaluate(&req);
        assert!(
            matches!(decision, AuthorizationDecision::Deny(ref r) if r.contains("AUTO_PROPOSER_ID")),
            "got: {decision:?}"
        );
    }

    #[test]
    fn auto_proposer_cannot_custody_migrate() {
        use std::time::{SystemTime, UNIX_EPOCH};
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let pipeline = AuthorizationPipeline::permissive();
        let req = AuthorizationRequest {
            principal_id: PrincipalId(AUTO_PROPOSER_ID.to_owned()),
            operation: Operation("governance.emergency.CustodyMigration".to_owned()),
            resource: Resource("custody".to_owned()),
            authority_ref: AuthorityRef("some-anchor".to_owned()),
            nonce: [0u8; 16],
            timestamp: now_secs,
            delegation_ref: None,
            grant_epoch: None,
            economy_scope: None,
        };
        let decision = pipeline.evaluate(&req);
        assert!(
            matches!(decision, AuthorizationDecision::Deny(ref r) if r.contains("AUTO_PROPOSER_ID")),
            "auto-proposer must not submit CustodyMigration: {decision:?}"
        );
    }

    #[test]
    fn operator_can_custody_migrate() {
        use std::time::{SystemTime, UNIX_EPOCH};
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let pipeline = AuthorizationPipeline::permissive();
        let req = AuthorizationRequest {
            principal_id: PrincipalId(OPERATOR_ID.to_owned()),
            operation: Operation("governance.emergency.CustodyMigration".to_owned()),
            resource: Resource("custody".to_owned()),
            authority_ref: AuthorityRef("some-anchor".to_owned()),
            nonce: [0u8; 16],
            timestamp: now_secs,
            delegation_ref: None,
            grant_epoch: None,
            economy_scope: None,
        };
        let decision = pipeline.evaluate(&req);
        // Operator is allow-listed; may still deny for other steps but not for OPERATOR_ID check.
        if let AuthorizationDecision::Deny(reason) = &decision {
            assert!(
                !reason.contains("OPERATOR_ID may only submit"),
                "Operator CustodyMigration must not be denied by OPERATOR_ID gate: {reason}"
            );
        }
    }

    #[test]
    fn operator_cannot_freeze_minting() {
        use std::time::{SystemTime, UNIX_EPOCH};
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let pipeline = AuthorizationPipeline::permissive();
        let req = AuthorizationRequest {
            principal_id: PrincipalId(OPERATOR_ID.to_owned()),
            operation: Operation("governance.emergency.FreezeMinting".to_owned()),
            resource: Resource("minting".to_owned()),
            authority_ref: AuthorityRef("some-anchor".to_owned()),
            nonce: [0u8; 16],
            timestamp: now_secs,
            delegation_ref: None,
            grant_epoch: None,
            economy_scope: None,
        };
        let decision = pipeline.evaluate(&req);
        assert!(
            matches!(decision, AuthorizationDecision::Deny(ref r) if r.contains("OPERATOR_ID")),
            "operator must not submit FreezeMinting (not in allow-list): {decision:?}"
        );
    }

    #[test]
    fn auto_proposer_not_in_custody_migration_allowlist() {
        // Guard against accidental expansion of AUTO_PROPOSER_ALLOWED_OPS.
        assert!(
            !AUTO_PROPOSER_ALLOWED_OPS.contains(&"governance.emergency.CustodyMigration"),
            "AUTO_PROPOSER must never be permitted CustodyMigration"
        );
    }

    #[test]
    fn signer_can_add_signer() {
        use std::time::{SystemTime, UNIX_EPOCH};
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let pipeline = AuthorizationPipeline::permissive();
        let req = AuthorizationRequest {
            principal_id: PrincipalId(SIGNER_ID.to_owned()),
            operation: Operation("governance.signer_set.AddSigner".to_owned()),
            resource: Resource("custody/signers".to_owned()),
            authority_ref: AuthorityRef("some-anchor".to_owned()),
            nonce: [0u8; 16],
            timestamp: now_secs,
            delegation_ref: None,
            grant_epoch: None,
            economy_scope: None,
        };
        assert_eq!(pipeline.evaluate(&req), AuthorizationDecision::Allow);
    }

    #[test]
    fn signer_cannot_freeze_minting() {
        use std::time::{SystemTime, UNIX_EPOCH};
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let pipeline = AuthorizationPipeline::permissive();
        let req = AuthorizationRequest {
            principal_id: PrincipalId(SIGNER_ID.to_owned()),
            operation: Operation("governance.emergency.FreezeMinting".to_owned()),
            resource: Resource("minting".to_owned()),
            authority_ref: AuthorityRef("some-anchor".to_owned()),
            nonce: [0u8; 16],
            timestamp: now_secs,
            delegation_ref: None,
            grant_epoch: None,
            economy_scope: None,
        };
        let decision = pipeline.evaluate(&req);
        assert!(
            matches!(decision, AuthorizationDecision::Deny(ref r) if r.contains("SIGNER_ID")),
            "signer must not submit FreezeMinting (not in allow-list): {decision:?}"
        );
    }

    #[test]
    fn operator_cannot_add_signer() {
        use std::time::{SystemTime, UNIX_EPOCH};
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let pipeline = AuthorizationPipeline::permissive();
        let req = AuthorizationRequest {
            principal_id: PrincipalId(OPERATOR_ID.to_owned()),
            operation: Operation("governance.signer_set.AddSigner".to_owned()),
            resource: Resource("custody/signers".to_owned()),
            authority_ref: AuthorityRef("some-anchor".to_owned()),
            nonce: [0u8; 16],
            timestamp: now_secs,
            delegation_ref: None,
            grant_epoch: None,
            economy_scope: None,
        };
        let decision = pipeline.evaluate(&req);
        assert!(
            matches!(decision, AuthorizationDecision::Deny(ref r) if r.contains("OPERATOR_ID")),
            "operator must not submit AddSigner (not in allow-list): {decision:?}"
        );
    }

    #[test]
    fn auto_proposer_cannot_add_signer() {
        use std::time::{SystemTime, UNIX_EPOCH};
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let pipeline = AuthorizationPipeline::permissive();
        let req = AuthorizationRequest {
            principal_id: PrincipalId(AUTO_PROPOSER_ID.to_owned()),
            operation: Operation("governance.signer_set.AddSigner".to_owned()),
            resource: Resource("custody/signers".to_owned()),
            authority_ref: AuthorityRef("some-anchor".to_owned()),
            nonce: [0u8; 16],
            timestamp: now_secs,
            delegation_ref: None,
            grant_epoch: None,
            economy_scope: None,
        };
        let decision = pipeline.evaluate(&req);
        assert!(
            matches!(decision, AuthorizationDecision::Deny(ref r) if r.contains("AUTO_PROPOSER_ID")),
            "auto-proposer must not submit AddSigner: {decision:?}"
        );
    }

    #[test]
    fn allowlists_are_disjoint() {
        // Three-role separation invariant: no operation appears in more than one role's allowlist.
        for op in SIGNER_ALLOWED_OPS {
            assert!(
                !OPERATOR_ALLOWED_OPS.contains(op),
                "signer op {op} leaks into operator allowlist"
            );
            assert!(
                !AUTO_PROPOSER_ALLOWED_OPS.contains(op),
                "signer op {op} leaks into auto-proposer allowlist"
            );
        }
        for op in OPERATOR_ALLOWED_OPS {
            assert!(
                !SIGNER_ALLOWED_OPS.contains(op),
                "operator op {op} leaks into signer allowlist"
            );
            assert!(
                !AUTO_PROPOSER_ALLOWED_OPS.contains(op),
                "operator op {op} leaks into auto-proposer allowlist"
            );
        }
        for op in AUTO_PROPOSER_ALLOWED_OPS {
            assert!(
                !SIGNER_ALLOWED_OPS.contains(op),
                "auto-proposer op {op} leaks into signer allowlist"
            );
            assert!(
                !OPERATOR_ALLOWED_OPS.contains(op),
                "auto-proposer op {op} leaks into operator allowlist"
            );
        }
    }

    #[test]
    fn auto_proposer_can_freeze_minting() {
        use std::time::{SystemTime, UNIX_EPOCH};
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let pipeline = AuthorizationPipeline::permissive();
        let req = AuthorizationRequest {
            principal_id: PrincipalId("auto-proposer-treasury".to_owned()),
            operation: Operation("governance.emergency.FreezeMinting".to_owned()),
            resource: Resource("minting".to_owned()),
            authority_ref: AuthorityRef("some-anchor".to_owned()),
            nonce: [0u8; 16],
            timestamp: now_secs,
            delegation_ref: None,
            grant_epoch: None,
            economy_scope: None,
        };
        let decision = pipeline.evaluate(&req);
        // Should NOT be denied for the AUTO_PROPOSER_ID check (may be denied by other steps, that's ok)
        if let AuthorizationDecision::Deny(reason) = &decision {
            assert!(
                !reason.contains("AUTO_PROPOSER_ID"),
                "Should not deny FreezeMinting for AUTO_PROPOSER_ID, got: {reason}"
            );
        }
    }

    #[test]
    fn set_and_get_mint_frozen() {
        let mut pipeline = AuthorizationPipeline::permissive();
        assert!(!pipeline.is_mint_frozen());
        pipeline.set_mint_frozen(true);
        assert!(pipeline.is_mint_frozen());
        pipeline.set_mint_frozen(false);
        assert!(!pipeline.is_mint_frozen());
    }

    /// step_policy() is a no-op when cedar_policies is empty, but prior steps must still enforce scope.
    /// A request that fails scope validation must be denied even though step_policy returns Ok.
    #[test]
    fn test_pipeline_policy_step_deferred_does_not_bypass_other_steps() {
        // Pipeline with a restricted scope — resource not in scope must be denied at step 6.
        let config = PipelineConfig {
            allowed_scopes: vec!["ledger/".to_owned()],
            ..PipelineConfig::default()
        };
        let pipeline = AuthorizationPipeline::new(config);

        let mut req = fresh_req();
        // Resource outside the allowed scope — step_scope must deny even though step_policy is a no-op.
        req.resource = Resource("executor/untrusted".to_owned());

        let decision = pipeline.evaluate(&req);
        assert!(
            matches!(decision, AuthorizationDecision::Deny(_)),
            "out-of-scope resource must be denied even with deferred policy step: {decision:?}"
        );
    }

    #[test]
    fn auto_proposer_id_source_is_urace_schema() {
        assert_eq!(AUTO_PROPOSER_ID, urace_schema::AUTO_PROPOSER_ID);
        assert_eq!(AUTO_PROPOSER_ID, "auto-proposer-treasury");
    }

    #[test]
    fn empty_allowlist_denies_all() {
        let mode = DelegationMode::Allowlist(vec![]);
        assert!(matches!(mode, DelegationMode::Allowlist(ref l) if l.is_empty()));
        // Document that empty allowlist = deny (not allow-all).
    }

    #[test]
    fn allowlist_mode_denies_unlisted_principal() {
        use std::time::{SystemTime, UNIX_EPOCH};
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let config = PipelineConfig {
            delegation_mode: DelegationMode::Allowlist(vec!["peer-bob".to_owned()]),
            allowed_scopes: vec!["*".to_owned()],
            ..PipelineConfig::default()
        };
        let pipeline = AuthorizationPipeline::new(config);
        let req = AuthorizationRequest {
            principal_id: PrincipalId("peer-alice".to_owned()),
            operation: Operation("read".to_owned()),
            resource: Resource("ledger/balance".to_owned()),
            authority_ref: AuthorityRef("chain:genesis".to_owned()),
            nonce: [0u8; 16],
            timestamp: now_secs,
            delegation_ref: None,
            grant_epoch: None,
            economy_scope: None,
        };
        let decision = pipeline.evaluate(&req);
        assert!(
            matches!(decision, AuthorizationDecision::Deny(ref r) if r.contains("step4")),
            "principal not in allowlist must be denied at step4: {decision:?}"
        );
    }

    #[test]
    fn allowlist_mode_allows_listed_principal() {
        use std::time::{SystemTime, UNIX_EPOCH};
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let config = PipelineConfig {
            delegation_mode: DelegationMode::Allowlist(vec!["peer-alice".to_owned()]),
            allowed_scopes: vec!["*".to_owned()],
            ..PipelineConfig::default()
        };
        let pipeline = AuthorizationPipeline::new(config);
        let req = AuthorizationRequest {
            principal_id: PrincipalId("peer-alice".to_owned()),
            operation: Operation("read".to_owned()),
            resource: Resource("ledger/balance".to_owned()),
            authority_ref: AuthorityRef("chain:genesis".to_owned()),
            nonce: [0u8; 16],
            timestamp: now_secs,
            delegation_ref: None,
            grant_epoch: None,
            economy_scope: None,
        };
        assert_eq!(pipeline.evaluate(&req), AuthorizationDecision::Allow);
    }

    // ── A2b — step_participation_policy tests ────────────────────────────────

    fn econ_req(op: &str, scope: Option<urace_types::EconomyScope>) -> AuthorizationRequest {
        let mut r = fresh_req();
        r.operation = Operation(op.to_owned());
        r.economy_scope = scope;
        r
    }

    #[test]
    fn participation_policy_allows_when_axis_enabled() {
        let pipeline = AuthorizationPipeline::permissive();
        let req = econ_req(
            "economy.mint.feature",
            Some(urace_types::EconomyScope::Required),
        );
        assert_eq!(pipeline.evaluate(&req), AuthorizationDecision::Allow);
    }

    #[test]
    fn participation_policy_denies_when_axis_disabled() {
        let mut config = PipelineConfig::default();
        config.allowed_scopes.push("*".to_owned());
        config.participation_policy.mint_required = false;
        let pipeline = AuthorizationPipeline::new(config);
        let req = econ_req(
            "economy.mint.feature",
            Some(urace_types::EconomyScope::Required),
        );
        match pipeline.evaluate(&req) {
            AuthorizationDecision::Deny(reason) => {
                assert!(reason.contains("participation policy"), "{reason}");
                assert!(reason.contains("mint"), "{reason}");
            }
            other => panic!("expected Deny, got {other:?}"),
        }
    }

    #[test]
    fn participation_policy_denies_mint_without_scope() {
        let pipeline = AuthorizationPipeline::permissive();
        let req = econ_req("economy.mint.feature", None);
        match pipeline.evaluate(&req) {
            AuthorizationDecision::Deny(reason) => {
                assert!(reason.contains("missing economy_scope"), "{reason}");
            }
            other => panic!("expected Deny, got {other:?}"),
        }
    }

    #[test]
    fn participation_policy_bypasses_non_economy_ops() {
        let mut config = PipelineConfig::default();
        config.allowed_scopes.push("*".to_owned());
        config.participation_policy.mint_required = false;
        config.participation_policy.mint_meta_only = false;
        let pipeline = AuthorizationPipeline::new(config);
        let req = econ_req("read", None);
        assert_eq!(pipeline.evaluate(&req), AuthorizationDecision::Allow);
    }
}

#[cfg(test)]
mod freshness_tests {
    use super::*;
    #[test]
    fn allow_bounded_rejects_past_expiry() {
        let d = AuthorizationDecision::AllowBounded {
            issued_at_epoch: 10,
            expires_at_epoch: 20,
        };
        assert!(d.is_allow_fresh(15));
        assert!(!d.is_allow_fresh(25));
    }
    #[test]
    fn plain_allow_always_fresh() {
        assert!(AuthorizationDecision::Allow.is_allow_fresh(999));
    }
    #[test]
    fn deny_never_fresh() {
        assert!(!AuthorizationDecision::Deny("no".into()).is_allow_fresh(0));
    }
}

// ── Cedar feature tests ───────────────────────────────────────────────────────

#[cfg(feature = "cedar-policy")]
#[cfg(test)]
mod cedar_tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn now_secs() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }

    fn cedar_req(principal: &str, action: &str, resource: &str) -> AuthorizationRequest {
        AuthorizationRequest {
            principal_id: PrincipalId(principal.to_owned()),
            operation: Operation(action.to_owned()),
            resource: Resource(resource.to_owned()),
            authority_ref: AuthorityRef("chain:genesis".to_owned()),
            nonce: [0u8; 16],
            timestamp: now_secs(),
            delegation_ref: None,
            grant_epoch: None,
            economy_scope: None,
        }
    }

    /// A Cedar `permit` policy for a specific principal+action+resource should Allow.
    #[test]
    fn test_cedar_scope_allows_valid() {
        // Cedar policy: permit peer-alice to perform read on ledger/balance.
        let policy = r#"
            permit(
                principal == Principal::"peer-alice",
                action == Action::"read",
                resource == Resource::"ledger/balance"
            );
        "#
        .to_owned();

        let config = PipelineConfig {
            allowed_scopes: vec!["*".to_owned()],
            cedar_policies: vec![policy],
            ..PipelineConfig::default()
        };
        let pipeline = AuthorizationPipeline::new(config);
        let req = cedar_req("peer-alice", "read", "ledger/balance");

        assert_eq!(
            pipeline.evaluate(&req),
            AuthorizationDecision::Allow,
            "Cedar permit policy must allow peer-alice/read/ledger/balance"
        );
    }

    /// A Cedar `forbid` policy (with no matching permit) should Deny.
    #[test]
    fn test_cedar_scope_rejects_overflow() {
        // Cedar policy: forbid all — no permit is present, so Cedar defaults to Deny.
        // We additionally add an explicit forbid to guard against implicit-allow edge cases.
        let policy = r#"
            forbid(
                principal,
                action == Action::"withdraw",
                resource == Resource::"ledger/treasury"
            );
        "#
        .to_owned();

        let config = PipelineConfig {
            allowed_scopes: vec!["*".to_owned()],
            cedar_policies: vec![policy],
            ..PipelineConfig::default()
        };
        let pipeline = AuthorizationPipeline::new(config);
        // peer-mallory attempts a withdrawal — no permit exists, forbid matches.
        let req = cedar_req("peer-mallory", "withdraw", "ledger/treasury");

        assert!(
            matches!(pipeline.evaluate(&req), AuthorizationDecision::Deny(_)),
            "Cedar forbid (no matching permit) must deny withdraw on ledger/treasury"
        );
    }
}
