//! R-6/R-7: BEP 5 Kademlia DHT + P2P peer discovery.
//!
//! Implementation phases:
//! R-6 — Kademlia routing table (256-bucket, XOR metric, K=20), peer discovery,
//!        admission gate, cartel guard, consensus, federation
//! R-7 — PeerExchange protocol, freeform routing
//! M22 — Kademlia subnet diversity
//! M25 — Sybil admission gate
//! M26 — Message replay guard
//! M27 — State root verification
//! M34 — Reputation source diversity
//! M59 — Connection fingerprinting (traffic isolation)
//! M66 — Network health threshold
//! M67 — Network-level rate limiting
//! M09 — Approval graph monitoring
//! M16 — Gossip integrity
//! M71 — Gossip flood throttle (in peer_exchange)

#[cfg(test)]
mod pipeline_tests;
#[cfg(any(test, feature = "p2p_integration_test"))]
pub mod test_helpers;

pub mod attestation;
pub mod bootstrap_incentive;
pub mod borrow_ledger;
pub mod cartel_guard;
pub mod consensus;
pub mod cross_verification;
pub mod delegation_verifier;
pub mod dispute;
pub mod domain_concentration;
pub mod federated_rag;
pub mod federation;
pub mod freeform_routing;
pub mod gossip_integrity;
pub mod gossip_registry;
pub mod graph_monitor;
pub mod inbound_monitor;
pub mod kademlia;
pub mod libp2p_transport;
pub mod mdns;
pub mod nat_traversal;
pub mod net_rate_limit;
pub mod net_utils;
pub mod network_health;
pub mod p2p_capabilities;
pub mod p2p_service;
pub mod pattern_registry;
pub mod peer_address_book;
pub mod peer_admission;
pub mod peer_discovery;
pub mod peer_exchange;
pub mod peer_improvement;
pub mod peer_revalidation;
pub mod peer_selection;
pub mod peer_task_router;
pub mod quic_transport;
pub mod rag_gossip;
pub mod rate_limiter;
pub mod regression_gossip;
pub mod relay_incentive;
pub mod replay_guard;
pub mod reputation;
pub mod reputation_diversity;
pub mod service_registry;
pub mod settlement_sink;
pub mod state_root;
pub mod sybil_gate;
pub mod sybil_registry;
pub mod task_execution_rpc;
pub mod threshold_attestation;
pub mod traffic_isolation;
pub mod transport;
pub mod transport_adapter_impl;

pub use cross_verification::{
    CrossVerificationReport, CrossVerifier, PeerVerificationResult, PeerVerifier,
};
pub use rag_gossip::{
    compute_embedding_commitment, encode_embedding, RagGossipEntry, RagGossipRegistry,
    RagMembershipProof,
};

pub use transport_adapter_impl::UdpTransportAdapter;

pub use cartel_guard::{
    check_chunk_concentration, check_subset_coordination, detect_subset_overreach,
    slash_cartel_cluster, CartelCheckResult, CartelGuard, IpBucketGuard, NoOpSlashSink, SlashEvent,
    SlashSink, SubsetCoordinationResult, SubsetOverreachResult, CARTEL_SLASH_RATE,
    SUBSET_OVERREACH_MIN_GRANTS, SUBSET_OVERREACH_THRESHOLD,
};
pub use consensus::{
    consensus_threshold, select_canonical_fork, ForkCandidate, SealProposal, SealVote,
    StateRootVerifier, VoteCollector,
};
pub use domain_concentration::{
    DomainConcentrationError, DomainConcentrationGuard, DomainConcentrationResult, DomainSlot,
    DOMAIN_CONCENTRATION_THRESHOLD, MAX_DOMAIN_SLOTS_PER_PEER,
};
pub use federation::{validate_authority_proof, FederationError, FederationStore, NetworkAnnounce};
pub use gossip_integrity::{
    gate_inbound_gossip, verify_gossip, verify_typed_gossip, GossipInboundVerdict,
    GossipVerifyResult, SignedGossip, GOSSIP_MAX_AGE_SECS,
};
pub use gossip_registry::{
    validate_envelope_structural, validate_envelope_with_key, GossipEnvelope, GossipMessageKind,
    GossipRegistryError, MAX_GOSSIP_PAYLOAD_BYTES,
};
pub use inbound_monitor::{
    ConnectionDirection, InboundAdmissionResult, InboundMonitor, MAX_INBOUND_SUBNET_FRACTION,
    MIN_CONNECTIONS_FOR_ENFORCEMENT,
};
pub use kademlia::{
    BucketRefreshScheduler, KBucket, KademliaTable, NodeInfo, PeerCollateral, MIN_COLLATERAL_UCR,
};
pub use net_utils::{subnet24_from_endpoint, subnet_prefix_str, Subnet24};
pub use transport::{
    new_txid, InboundMessage, KademliaMessage, NodeContact, TransportError, UdpTransport,
    MAX_UDP_PAYLOAD, RPC_TIMEOUT_SECS,
};
// Delegation credential verification for inbound P2P application messages.
pub use delegation_verifier::{DelegationVerificationError, DelegationVerifier};
// Wave 4B — libp2p transport backend.
pub use attestation::{
    AttestError, AttestRequest, AttestResponse, AttestVerdict, ContradictAck, ContradictRequest,
    IndependentValidatorThreshold, QuorumAttestationCollector, QuorumConfig, QuorumVerdict,
};
pub use borrow_ledger::{
    record_borrow_cost, record_borrow_cost_to, BorrowLedgerError, BorrowRecord,
};
pub use federation::{build_signed_proof, validate_signed_authority_proof};
pub use libp2p_transport::{
    AdmissionChecker, AllowAllAdmission, DenyAllAdmission, Libp2pConfig, Libp2pGossipBridge,
    Libp2pTransport, OutboundMessage, SignedGossipEnvelope, UraceBehaviour, UraceCodec,
    UraceRequest, UraceResponse, URACE_APP_PROTOCOL, URACE_GOSSIP_TOPIC, URACE_IDENTIFY_PROTOCOL,
};
pub use p2p_capabilities::{CapabilityRegistry, PeerCapabilities};
pub use p2p_service::AssetAnnouncementMsg;
pub use pattern_registry::{PatternRegistry, TaskPatternRecord};
pub use peer_address_book::{PeerAddressBook, PeerAddrs};
pub use peer_discovery::{
    AdmissionGate, DiscoverySession, JurisdictionCode, JurisdictionGuard, PeerAdmissionRecord,
    PeerAdmissionState, MAX_JURISDICTION_FRACTION, PEER_EXPIRY_SECS,
};
pub use peer_improvement::{ImprovementError, ImprovementLoop, PeerImprovementRecord};
pub use peer_selection::{PeerCandidate, PeerSelector, ScoringParams, SelectionStatus};
pub use peer_task_router::{
    market_clear, PeerTaskRouter, RoutingDecision, TaskBid, TaskBidRequest,
};

// M25 — Sybil admission gate
pub use sybil_gate::{
    check_collateral_admission, CollateralAdmissionResult, SybilAdmissionResult, SybilGate,
    MAX_NEW_PEERS_PER_SUBNET_PER_HOUR, MIN_ADMISSION_COLLATERAL_UCR, SYBIL_WINDOW_SECS,
};

// M25-ext — Cross-node sybil registry
pub use sybil_registry::{CollateralRecord, SybilRegistry};

// M26 — Message replay guard
pub use replay_guard::{ReplayGuard, ReplayResult, REPLAY_WINDOW_SECS};

// M27 — State root verification
pub use state_root::{
    assert_state_root, compute_state_root, verify_state_root, StateRoot, StateRootError,
};

// M59 — Connection fingerprinting
pub use traffic_isolation::{ConnectionFingerprint, FingerprintStore};

// M67 — Network-level rate limiting
pub use net_rate_limit::{
    MessageClass, NetRateLimiter, NetRateResult, NET_RATE_BYTES_PER_SEC, NET_RATE_MESSAGES_PER_SEC,
    NET_RATE_WINDOW_SECS,
};

// Phase 3-C — Per-peer task rate limiter
pub use rate_limiter::{
    PeerRateLimiter, RateLimitResult, DEFAULT_BUCKET_CAPACITY, DEFAULT_REFILL_RATE,
};

// Phase 4 — Autonolas ServiceRegistry adaptation
pub use service_registry::{
    ServiceEntry, ServiceRegistry, ServiceState, SERVICE_MIN_KARMA_FOR_ACTIVE,
};

// G-07 — PeerAdmissionContract: typed transport↔trust boundary (Phase 5)
pub use peer_admission::{
    AdmissionDecision, CartelGuardAdmissionAdapter, PeerAdmissionContract, PeerAdmissionError,
    QuarantineToken, SybilGateAdmissionAdapter,
};

// G-10 — Reputation graph-edge anti-collusion
pub use peer_admission::{CollisionDetector, NoOpCollisionDetector};

// Settlement decoupling — P2P emits events through this trait; the binary wires the real adapter.
pub use settlement_sink::{noop_sink, NoopSettlementSink, SettlementSink};

// N1 — QUIC-v1 transport builder with TCP fallback.
pub use quic_transport::{build_transport, UraceP2pConfig};

// N2 — FROST-Ed25519 threshold attestations.
#[cfg(any(test, feature = "p2p_integration_test"))]
pub use threshold_attestation::{test_keygen, test_sign};
pub use threshold_attestation::{SignedAttestation, SigningSession, ThresholdPolicy, Verdict};

// N3 — Regression test gossip protocol.
pub use regression_gossip::{
    IngestOutcome, RegressionGossipConfig, RegressionGossipIngestor, TestPublication,
};

// N4 — Federated RagIndex queries.
pub use federated_rag::{
    teaser, validate_query, EmptyRagHandler, FederatedRagConfig, FederatedRagEntry,
    FederatedRagHandler, RagQuery, RagResponse, MAX_K, MAX_TEASER_BYTES,
};

// N5 — Peer reputation ledger with economic slashing.
pub use reputation::{PeerRecord, ReputationLedger, SlashAction, SlashParams};

// N6 — Dispute resolution window + fisherman incentive.
pub use dispute::{Dispute, DisputeArena, DisputeConfig, DisputeOutcome};

// N7 — NAT traversal configuration via AutoNAT + DCUtR + circuit v2 relay.
pub use nat_traversal::{
    can_direct_dial, should_relay, BandwidthGuard, NatConfig, NatType, RelayMode,
};

// M09 — Approval graph monitoring.
pub use graph_monitor::ApprovalGraph;

// M66 — Network health threshold gate.
pub use network_health::{
    HealthCondition, NetworkHealthSnapshot, NetworkHealthStatus, MAX_CLUSTER_FRACTION,
    MAX_PEER_DECLINE_7D, MIN_ACTIVE_PEERS, MIN_COMPLETION_RATE_7D, MIN_DISTINCT_8_BLOCKS,
};

// M34 — Reputation source diversity.
pub use reputation_diversity::{
    adjusted_reputation, diversity_discount, DISCOUNT_FACTOR, MAX_SUBNET_FRACTION,
};
