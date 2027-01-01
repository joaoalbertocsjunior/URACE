pub mod authority;
pub mod cognitive_resume;
pub mod config_tune;

#[cfg(test)]
mod adversarial_tests;
pub mod delegation_credential;
pub mod destination;
pub mod dsse;
pub mod evidence_grader;
pub mod fleet_policy;
pub mod governance_guard;
pub mod intent_trace;
pub mod lexical_normalizer;
pub mod message_envelope;
pub mod pdp;
pub mod pep;
pub mod policy_store;
pub mod revocation;
pub mod roles;
pub mod token;

pub use authority::{
    check_mtime_changed, classify_operation, resolve, resolve_with_budget, resolve_with_class,
    resolve_with_config, start_policy_watcher, timelock_elapsed, AuthorityConfig, Autonomy,
    BudgetWindow, Objective, OperationClass, SessionBudget, BALANCED_BUDGET_MAX_OPS,
    BALANCED_BUDGET_WINDOW_SECS, CONSERVATIVE_BUDGET_MAX_OPS, HIGH_VALUE_TIMELOCK_SECS,
};
pub use destination::{anchor_from_config, drift_score, DriftOutcome, DRIFT_BLOCK, DRIFT_FLAG};
pub use fleet_policy::{FleetPolicy, FleetPolicyError, PolicyRule, PolicyStore};
pub use governance_guard::{GovernanceGuard, GovernanceGuardError, HumanOverrideToken};
pub use policy_store::{
    ExchangePolicy, ExchangePolicyStore, PolicyStoreError, PROTOCOL_VERSION, SCHEMA,
};

pub use pdp::{
    AuthorityRef, AuthorizationDecision, AuthorizationPipeline, AuthorizationRequest, Operation,
    PipelineConfig, PrincipalId, Resource, OPERATOR_ALLOWED_OPS, OPERATOR_ID, SIGNER_ALLOWED_OPS,
    SIGNER_ID,
};
pub use pep::{
    AuthorizationError, CliEnforcementPoint, EconomicLedgerEnforcementPoint, EnforcementPoint,
    HttpApiEnforcementPoint, P2PEnforcementPoint,
};

pub use config_tune::{
    apply as apply_config_tune, classify as classify_config_tune, ConfigTuneAuthority,
    ConfigTuneError, ConfigTuneProposal, ConfigTuneTier, TuneDecision, TuneEvent, TuneField,
    SOFT_WARN_TOLERANCE_BPS,
};
pub use delegation_credential::{CapabilityAttenuation, DelegationCredential, DelegationError};
pub use dsse::{DsseEnvelope, DsseError, DsseSignature};
pub use evidence_grader::{
    grade_or_e0, ArtifactRef, DefaultEvidenceGrader, EvidenceError, EvidenceGrade, EvidenceGrader,
    EvidenceSource, GradedClaim, BPS_DENOMINATOR,
};
pub use lexical_normalizer::{admit, contains_phrase, AdmissionError, Normalized};
pub use message_envelope::{EnvelopeError, MessageEnvelope, MAX_ENVELOPE_BYTES};
pub use revocation::RevocationRegistry;
pub use token::{
    AuthorityToken, NonceRegistry, TokenError, DEFAULT_NONCE_REGISTRY_CAPACITY,
    MAX_LIFETIME_EPOCHS, TOKEN_DOMAIN, TOKEN_VERSION,
};

// regex_lite is a no-std-compatible regex engine (MIT), no PCRE dependency.
// Used only in authority.rs for weakening-verb pattern matching.
