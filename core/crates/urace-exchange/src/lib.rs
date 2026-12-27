//! `urace-exchange` — P2P feature market: catalog, equity, matching, policy, and runtime registry.
// p2p_marketplace feature is OFF by default — do not add to workspace [features] default.

// PR-C: borrow price ceiling enforcement.
pub mod price_ceiling;

// Compositional borrow pricing — mild discount compounding with DAG depth.
pub mod composition_pricing;
pub use composition_pricing::{composed_borrow_price, discount_factor, COMPOSITION_DISCOUNT};
pub use price_ceiling::{BorrowPriceCeiling, CeilingError, DefaultBorrowPriceCeiling};

// Wave 8: COMP — Native semantic composition engine
pub mod capability_model;
pub mod composition;
pub mod fragment_registry;
pub mod lifecycle;
pub mod gap_detector;

pub mod local_store;
pub mod dependency_dag;
pub mod equity_auto_trade;
pub mod feature_set;
pub mod fragment;
pub mod genesis_catalog;
#[cfg(test)] mod pipeline_tests;
pub mod set_equity;
pub mod fragment_availability;
pub mod fragment_store;
pub mod feature_catalog;
pub mod feature_equity;
pub mod feature_matcher;
pub mod feature_policy;
pub mod local_feature_sources;
pub mod runtime_features;
pub mod resolve_selector;
pub mod freeform_resolve;
pub mod selection;
pub mod semantic_dedup;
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
#[cfg(feature = "p2p_marketplace")]
pub use equity_auto_trade::{build_cancel_row, build_fill_row};
pub use feature_catalog::{AtomDescriptor, CatalogError, FeatureAtom, FeatureCatalog, Lifecycle};
pub use semantic_dedup::{
    MetaLogicEvidence, SemanticBackend, SemanticDedup, SemanticDupError, SemanticFingerprinter,
};
pub use feature_equity::{EquityError, EquityPosition, FeatureEquityLedger, ReassemblyKey};
pub use feature_matcher::{best_match, match_features, MatchScore};
pub use feature_policy::{EffectivePolicy, FeaturePolicy, PolicyError};
pub use local_feature_sources::{
    compute_local_source_binding, resolve_local_source_binding, BindingStatus, SourceBindingError,
    SourceBindingResult, SourceFileEntry,
};
pub use runtime_features::{FeatureRegistry, RegistryError, RuntimeFeature};
pub use feature_set::{build_set, FeatureSet, SetCompositionError};
pub use set_equity::{SetBorrowError, SetEquityLedger};
pub use fragment::{
    fragment_atom, reconstruct_atom_gated, reconstruct_atom_hmac_verified,
    verify_reassembly_key_hmac, shard_fragment_id, FeatureFragment, FragmentError,
};
pub use fragment_availability::{compute_shard_commitment, prove_availability, verify_availability, ShardCommitment};
pub use fragment_store::{FragmentStore, StoreError};
pub use genesis_catalog::{seed_genesis_catalog, GENESIS_PUBLISHER_ID};
pub use dependency_dag::{DagError, DagNode, DagResolution, resolve_dag};
pub use local_store::{LocalCapabilityStore, LocalStoreError};
