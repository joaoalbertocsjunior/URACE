pub mod authority;
pub mod cognitive_resume;

#[cfg(test)]
mod adversarial_tests;
pub mod delegation_credential;
pub mod destination;
pub mod dsse;
pub mod fleet_policy;
pub mod governance_guard;
pub mod intent_trace;
pub mod message_envelope;
pub mod pdp;
pub mod pep;
pub mod policy_store;
pub mod revocation;
pub mod roles;

pub use authority::{
    check_mtime_changed, classify_operation, resolve, resolve_with_budget, resolve_with_class,
    resolve_with_config, start_policy_watcher, timelock_elapsed, AuthorityConfig, Autonomy,
    BudgetWindow, HIGH_VALUE_TIMELOCK_SECS, BALANCED_BUDGET_MAX_OPS, BALANCED_BUDGET_WINDOW_SECS,
    CONSERVATIVE_BUDGET_MAX_OPS, Objective, OperationClass, SessionBudget,
};
pub use destination::{anchor_from_config, drift_score, DriftOutcome, DRIFT_BLOCK, DRIFT_FLAG};
pub use fleet_policy::{FleetPolicy, FleetPolicyError, PolicyRule, PolicyStore};
pub use governance_guard::{GovernanceGuard, GovernanceGuardError, HumanOverrideToken};
pub use policy_store::{
    ExchangePolicy, ExchangePolicyStore, PolicyStoreError, PROTOCOL_VERSION, SCHEMA,
};

pub use pdp::{
    AuthorizationDecision, AuthorizationPipeline, AuthorizationRequest,
    AuthorityRef, Operation, PipelineConfig, PrincipalId, Resource,
    OPERATOR_ALLOWED_OPS, OPERATOR_ID, SIGNER_ALLOWED_OPS, SIGNER_ID,
};
pub use pep::{
    AuthorizationError, CliEnforcementPoint, EconomicLedgerEnforcementPoint,
    EnforcementPoint, HttpApiEnforcementPoint, P2PEnforcementPoint,
};

pub use message_envelope::{MessageEnvelope, EnvelopeError, MAX_ENVELOPE_BYTES};
pub use dsse::{DsseEnvelope, DsseError, DsseSignature};
pub use delegation_credential::{DelegationCredential, CapabilityAttenuation, DelegationError};
pub use revocation::RevocationRegistry;

// regex_lite is a no-std-compatible regex engine (MIT), no PCRE dependency.
// Used only in authority.rs for weakening-verb pattern matching.
