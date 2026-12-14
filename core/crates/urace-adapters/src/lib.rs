//! Optional Tier 2 & Tier 3 adapter interfaces for URACE.
//!
//! All adapters are behind Cargo feature flags (`default = []`).
//! Enable only what your deployment requires. The kernel boots and passes
//! all governance tests with every adapter disabled.

pub mod temporal;
pub mod temporal_workflow;
pub mod policy;
pub mod provenance;
pub mod p2p_transport;
pub mod settlement;
pub mod inference;
pub mod cedar_policy;
pub mod opa_policy;
pub mod policy_switcher;
pub mod provenance_attestation;
pub mod sigstore_verifier;
pub mod mesh_llm;
pub mod langgraph;
pub mod olas;
pub mod spiffe;
pub mod immudb;
pub mod openbao;
pub mod llm_api;
pub mod llm_api_router;
pub mod otel;
pub mod intoto;

pub use cedar_policy::CedarPolicyAdapter;
pub use llm_api::LlmApiAdapter;
pub use opa_policy::{OpaDecision, OpaPolicyAdapter, OpaQuery};
pub use policy_switcher::{PolicyBackend, PolicySwitcher};
pub use provenance_attestation::{AttestationGenerator, AttestationPredicate, AttestationSubject, WorkAttestation};
pub use sigstore_verifier::{SignedAttestation, SigstoreVerifier, VerificationResult};
