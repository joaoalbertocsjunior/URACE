//! Optional Tier 2 & Tier 3 adapter interfaces for URACE.
//!
//! All adapters are behind Cargo feature flags (`default = []`).
//! Enable only what your deployment requires. The kernel boots and passes
//! all governance tests with every adapter disabled.

pub mod temporal;
pub mod policy;
pub mod provenance;
pub mod p2p_transport;
pub mod settlement;
pub mod inference;
// Cycle 47: LLM API adapter and router (Sprints 198, 219)
pub mod llm_api;
pub mod llm_api_router;
