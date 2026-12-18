//! `urace-capabilities` — Native semantic composition engine (Wave 8).
//!
//! Provides recursive decomposition and composition of capabilities while
//! preserving semantics, contracts, constraints, dependencies, provenance,
//! and validation evidence. Backed by a petgraph DAG.

pub mod capability;
pub mod composition;
pub mod decomposition;
pub mod gap_detector;
pub mod validation;

pub use capability::{
    Capability, CapabilityContract, CapabilityState, Composition, ContractParam, DependencyKind,
    Fragment, SemanticDescriptor,
};
pub use composition::{CapabilityGraph, CompositionEngine, CompositionError};
pub use decomposition::{DecompositionEngine, MinimalityAssessment};
pub use gap_detector::{BridgeFragment, CapabilityGap, GapDetector};
pub use validation::{CompositionValidator, ValidationResult};
