//! `urace-exchange` — P2P feature market: catalog, equity, matching, policy, and runtime registry.
// p2p_marketplace feature is OFF by default — do not add to workspace [features] default.

// PR-C: borrow price ceiling enforcement.
pub mod price_ceiling;

// Parity #78 — 17-axis FairQuote model + quality/savings guarantee gate.
pub mod borrow_quality_gate;
pub mod fair_quote;
pub use borrow_quality_gate::{
    check_quality_and_savings, ExecutorDirectRef, QualityGateError, QualitySavingsOutcome,
};
pub use fair_quote::{
    DeprecationState, DriftBondState, EconomyScope, EvidenceGrade, FairQuote, FairQuoteContext,
    FairQuoteError, SettlementRail, SubsidyPhase, BPS_SCALE, FAIR_QUOTE_SCHEMA_VERSION,
    MAX_AXIS_DELTA_BPS, MAX_TOTAL_DELTA_BPS, MIN_AXIS_DELTA_BPS, MIN_TOTAL_DELTA_BPS,
};

// Compositional borrow pricing — mild discount compounding with DAG depth.
pub mod composition_pricing;
pub use composition_pricing::{composed_borrow_price, discount_factor, COMPOSITION_DISCOUNT};
pub use price_ceiling::{BorrowPriceCeiling, CeilingError, DefaultBorrowPriceCeiling};

// Wave 8: COMP — Native semantic composition engine
pub mod bridge;
pub mod capability_model;
pub mod composition;
pub mod fragment_registry;
pub mod gap_detector;
pub mod lifecycle;
pub mod meta_logic_envelope;
pub mod size_class_registry;

pub mod dependency_dag;
pub mod equity_auto_trade;
pub mod feature_catalog;
pub mod feature_equity;
pub mod feature_matcher;
pub mod feature_policy;
pub mod feature_set;
pub mod fragment;
pub mod fragment_availability;
pub mod fragment_store;
pub mod genesis_catalog;
pub mod local_feature_sources;
pub mod local_store;
#[cfg(test)]
mod pipeline_tests;
pub mod runtime_features;
pub mod resolve_selector;
pub mod freeform_resolve;
pub mod selection;
pub mod semantic_dedup;
pub mod set_equity;
pub use resolve_selector::{
    resolve, resolve_batch, ResolveDecision, ResolveError, ResolveQuery, ResolveStrategy,
};
pub use freeform_resolve::{
    resolve_freeform_prompt, FreeformCostInputs, FreeformResolution, FreeformResolveError,
};
pub use selection::{
    select_preferred, SelectionCandidate, SelectionError, SelectionPreference,
    DEFAULT_QUALITY_FLOOR_META,
};

// Pure computation helpers and types: unconditionally re-exported.
pub use equity_auto_trade::{
    evaluate_auto_buy_listing, evaluate_auto_sell_position, feature_depletion_status,
    listing_state, open_listings, supply_pressure, AutoBuyConfig, AutoBuyContext, AutoBuyFill,
    AutoBuyReport, AutoMintConfig, AutoSellConfig, AutoSellContext, AutoSellListed, AutoSellReport,
    AutoSkip, AutoTradeConfig, AutoTradeError, AutoTradePreset, DepletionState, DepletionStatus,
    EquityListing, ListingState,
};

// Live spend-path row builders: only available when p2p_marketplace is explicitly enabled.
pub use bridge::{Bridge, BridgeError, BridgeId, BridgeRegistry};
pub use dependency_dag::{resolve_dag, DagError, DagNode, DagResolution};
#[cfg(feature = "p2p_marketplace")]
pub use equity_auto_trade::{build_cancel_row, build_fill_row};
pub use feature_catalog::{AtomDescriptor, CatalogError, FeatureAtom, FeatureCatalog, Lifecycle};
pub use feature_equity::{EquityError, EquityPosition, FeatureEquityLedger, ReassemblyKey};
pub use feature_matcher::{best_match, match_features, MatchScore};
pub use feature_policy::{EffectivePolicy, FeaturePolicy, PolicyError};
pub use feature_set::{build_set, FeatureSet, SetCompositionError};
pub use fragment::{
    fragment_atom, reconstruct_atom_gated, reconstruct_atom_hmac_verified, shard_fragment_id,
    verify_reassembly_key_hmac, FeatureFragment, FragmentError,
};
pub use fragment_availability::{
    compute_shard_commitment, prove_availability, verify_availability, ShardCommitment,
};
pub use fragment_store::{FragmentStore, StoreError};
pub use genesis_catalog::{seed_genesis_catalog, GENESIS_PUBLISHER_ID};
pub use local_feature_sources::{
    compute_local_source_binding, resolve_local_source_binding, BindingStatus, SourceBindingError,
    SourceBindingResult, SourceFileEntry,
};
pub use local_store::{LocalCapabilityStore, LocalStoreError};
pub use meta_logic_envelope::{EnvelopeError, EnvelopeId, MetaLogicEnvelope};
pub use size_class_registry::{
    RegistryError as SizeClassRegistryError, SizeClassRegistry, SizeClassRegistryConfig,
    DEFAULT_PROMOTION_THRESHOLD,
};
pub use runtime_features::{FeatureRegistry, RegistryError, RuntimeFeature};
pub use semantic_dedup::{
    MetaLogicEvidence, SemanticBackend, SemanticDedup, SemanticDupError, SemanticFingerprinter,
};
pub use set_equity::{SetBorrowError, SetEquityLedger};
