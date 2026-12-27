pub mod authority;
pub mod economy_scope;
pub mod executor_contract;
pub mod language_detector;
pub mod ledger;
pub mod net;
pub mod peer;
pub mod primitives;
pub mod size_class;
pub mod source;
pub mod source_provenance;
pub mod stopwords;
pub mod work;

pub use authority::{AuthorityOutcome, AuthorityResolution};
pub use economy_scope::EconomyScope;
pub use executor_contract::{
    authority_tokens_equal, BoundedWorkRequest, BoundedWorkRequestBuilder, CancellationReceipt,
    Capability, ExecutionHandle, ExecutionResult, ExecutionStatus, ExecutorAdapter,
    ExecutorAdapterError, RequestId,
};
pub use language_detector::{DetectionError, LanguageDetectionBackend, LanguageDetector};
pub use ledger::{BalanceSnapshot, CreditEntry, LedgerEntry};
pub use net::{
    GossipEnvelope, GossipMessageKind, GossipRegistryError, NetError, RawBytes, TransportAdapter,
    TransportHandle, GOSSIP_MAX_AGE_SECS, MAX_GOSSIP_PAYLOAD_BYTES,
};
pub use peer::{NodeInfo, PeerRecord};
pub use primitives::{
    check_authority_closure, check_governing_record_fields, determine_revalidation_scope,
    gap_severity, integrity_gap_catalog, is_known_gap_kind, validate,
    validate_alternative_considered, validate_archive_amendment, validate_bridge_record,
    validate_change_validation, validate_classification_batch, validate_classification_result,
    validate_cognitive_resume_context, validate_compaction_event, validate_compaction_index,
    validate_compaction_manifest, validate_compaction_summary, validate_customization_record,
    validate_decision_record, validate_derived_system_manifest, validate_digest_value,
    validate_error_record, validate_execution_budget, validate_executor_attribution,
    validate_failure_record, validate_identifier, validate_lexical_formula, validate_metric_effect,
    validate_metric_snapshot, validate_operation_dependency, validate_orchestrator_record,
    validate_outcome_feedback, validate_ownership_marker, validate_pattern_adoption_record,
    validate_pattern_exclusion_record, validate_producer_consumer_contract, validate_product_scope,
    validate_quality_delta, validate_quality_state_entry, validate_reasoning_step,
    validate_recovery_manifest, validate_reingestion_record, validate_retention_policy,
    validate_revalidation_scope, validate_scheduled_task, validate_source_binding_record,
    validate_source_binding_supersession, validate_stale_lock_observation,
    validate_status_transition, validate_technique_application_record, validate_transaction,
    validate_unit_float, validate_usage_record, validate_validation_check,
    validate_validation_result, validate_wake_condition, GapEntry, PrimitivesError,
    GOVERNING_RECORD_REQUIRED, PRODUCT_SCOPE_VALUES, REVALIDATION_SCOPES,
};
pub use size_class::SizeClass;
pub use source::{SourceRecord, SourceStatus, StatusHistoryEntry};
pub use source_provenance::SourceProvenance;
pub use stopwords::Stopwords;
pub use work::{WorkBid, WorkReceipt, WorkTask};
