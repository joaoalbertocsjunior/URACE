pub mod authority;
pub mod economy_scope;
pub mod executor_contract;
pub mod language_detector;
pub mod ledger;
pub mod net;
pub mod peer;
pub mod primitives;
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
    GossipEnvelope, GossipMessageKind, GossipRegistryError, GOSSIP_MAX_AGE_SECS,
    MAX_GOSSIP_PAYLOAD_BYTES, NetError, RawBytes, TransportAdapter, TransportHandle,
};
pub use peer::{NodeInfo, PeerRecord};
pub use primitives::{
    PrimitivesError, PRODUCT_SCOPE_VALUES, GOVERNING_RECORD_REQUIRED, REVALIDATION_SCOPES,
    GapEntry,
    check_authority_closure, check_governing_record_fields, determine_revalidation_scope,
    gap_severity, integrity_gap_catalog, is_known_gap_kind, validate, validate_revalidation_scope,
    validate_identifier, validate_digest_value, validate_unit_float, validate_product_scope,
    validate_status_transition, validate_metric_effect, validate_metric_snapshot,
    validate_executor_attribution, validate_validation_check, validate_validation_result,
    validate_change_validation, validate_error_record, validate_failure_record,
    validate_execution_budget, validate_recovery_manifest, validate_usage_record,
    validate_wake_condition, validate_transaction, validate_ownership_marker,
    validate_stale_lock_observation, validate_reasoning_step, validate_outcome_feedback,
    validate_alternative_considered, validate_decision_record, validate_retention_policy,
    validate_compaction_summary, validate_compaction_event, validate_compaction_manifest,
    validate_compaction_index, validate_archive_amendment, validate_source_binding_supersession,
    validate_source_binding_record, validate_technique_application_record,
    validate_cognitive_resume_context, validate_bridge_record, validate_orchestrator_record,
    validate_scheduled_task, validate_customization_record, validate_lexical_formula,
    validate_classification_result, validate_classification_batch,
    validate_pattern_adoption_record, validate_pattern_exclusion_record,
    validate_derived_system_manifest, validate_quality_delta, validate_reingestion_record,
    validate_operation_dependency, validate_quality_state_entry,
    validate_producer_consumer_contract,
};
pub use source::{SourceRecord, SourceStatus, StatusHistoryEntry};
pub use source_provenance::SourceProvenance;
pub use stopwords::Stopwords;
pub use work::{WorkBid, WorkReceipt, WorkTask};
