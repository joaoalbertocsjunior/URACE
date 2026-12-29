//! E2 — Two-node networked end-to-end (in-process).
//!
//! Exercises FROST threshold attestations, regression gossip ingestion,
//! peer reputation scoring, and dispute resolution using in-process instances.
//! No real network sockets or LLM calls are made.

use urace_p2p::{
    dispute::{Dispute, DisputeArena, DisputeConfig, DisputeOutcome},
    regression_gossip::{
        IngestOutcome, RegressionGossipConfig, RegressionGossipIngestor, TestPublication,
    },
    reputation::{ReputationLedger, SlashParams},
    threshold_attestation::{SignedAttestation, ThresholdPolicy, Verdict},
};
// test_keygen and test_sign are gated on `any(test, feature = "p2p_integration_test")`.
// urace-p2p is a dev-dep of urace with features = ["p2p_integration_test"].
use urace_p2p::{test_keygen, test_sign};

// ── E2 tests ──────────────────────────────────────────────────────────────────

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_node_full_cycle_with_dispute() {
    // 1. Generate FROST keys: 2-of-2 threshold (node_a + node_b both required).
    let (packages, pubkey) = test_keygen(2, 2).expect("keygen must succeed");
    let policy = ThresholdPolicy {
        threshold: 2,
        total: 2,
        public_key: pubkey,
    };

    // 2. node_a produces claim "claim-e2-001" and creates a valid attestation.
    //    Payload mirrors SignedAttestation::signing_payload(): "<claim_id>:<verdict_str>".
    let claim_id = "claim-e2-001";
    let message = format!("{claim_id}:accept").into_bytes();
    let sig_bytes =
        test_sign(&policy, &packages, &message).expect("test_sign must succeed for 2-of-2");

    let attestation = SignedAttestation {
        claim_id: claim_id.into(),
        verdict: Verdict::Accept,
        signature_bytes: sig_bytes,
        signer_indices: vec![0, 1],
    };

    // 3. Verify the threshold attestation.
    let verified = attestation.verify(&policy).expect("verify must not error");
    assert!(verified, "2-of-2 attestation must verify successfully");

    // 4. node_a gossips a TestPublication to node_b via RegressionGossipIngestor.
    let gossip_cfg = RegressionGossipConfig {
        max_imports_per_peer_per_epoch: 10,
        quarantine_epochs: 1,
        current_epoch: 0,
    };
    let mut ingestor =
        RegressionGossipIngestor::new(policy.clone(), vec!["node_a".into()], gossip_cfg);

    let publication = TestPublication {
        test_name: "test_rate_limit".into(),
        test_body: "#[test] fn test_rate_limit() { assert!(true); }".into(),
        source_claim_id: claim_id.into(),
        source_peer_id: "node_a".into(),
        attestation,
    };

    // 5. Ingest: valid publication must be quarantined pending soak epoch.
    let outcome = ingestor.ingest(&publication);
    assert!(
        matches!(outcome, IngestOutcome::Quarantined { active_at_epoch: 1 }),
        "valid publication must be quarantined until epoch 1; got: {outcome:?}"
    );

    // 6. node_a opens a dispute against a synthetic bad claim from node_b.
    //    DisputeArena does not re-verify the counter-attestation signature.
    let counter_att = SignedAttestation {
        claim_id: "claim-e2-bad".into(),
        verdict: Verdict::Reject {
            reason: "implementation is incorrect".into(),
        },
        signature_bytes: vec![0u8; 64],
        signer_indices: vec![0, 1],
    };
    let dispute = Dispute {
        dispute_id: "dispute-001".into(),
        claim_id: "claim-e2-bad".into(),
        challenger: "node_a".into(),
        counter_attestation: counter_att,
        stake_units: 15_000_000, // above default min (10_000_000)
        opened_at_epoch: 2,
    };

    let mut arena = DisputeArena::default();
    let config = DisputeConfig::default();
    // claim_accepted_at_epoch = 0, current_epoch = 2 (within 24-epoch window).
    arena
        .open(dispute, &config, 0, 2)
        .expect("dispute must open within window");
    assert_eq!(
        arena.open_count(),
        1,
        "one dispute must be open after open()"
    );

    // 7. Dispute resolves: challenger (node_a) wins.
    let reward_units = ((config.reward_pct_of_slash / 100.0) * 15_000_000.0) as u64;
    let resolved = arena
        .resolve(
            "dispute-001",
            DisputeOutcome::ChallengerWins {
                slash_targets: vec!["node_b".into()],
                reward_units,
            },
        )
        .expect("resolve must succeed for an open dispute");

    assert!(
        matches!(resolved, DisputeOutcome::ChallengerWins { .. }),
        "dispute must resolve as ChallengerWins; got: {resolved:?}"
    );
    assert_eq!(
        arena.open_count(),
        0,
        "arena must be empty after resolution"
    );

    // 8. Reputation ledger: record false attestation for node_b, correct for node_a.
    let mut reputation = ReputationLedger::new(0);
    let params = SlashParams::default();

    reputation.record_false("node_b");
    let score_b = reputation.score("node_b");
    assert!(
        score_b < 1.0,
        "node_b score must fall below 1.0 after false attestation; got: {score_b}"
    );

    reputation.record_correct("node_a");
    let score_a = reputation.score("node_a");
    assert_eq!(
        score_a, 1.0,
        "node_a score must be 1.0 after first correct attestation"
    );
    assert!(score_a > score_b, "honest node must outrank dishonest node");

    // Drive node_b's score below slash threshold.
    for _ in 0..10 {
        reputation.record_false("node_b");
    }
    let slash = reputation.maybe_slash("node_b", 1_000_000, &params);
    assert!(
        slash.is_some(),
        "low-reputation node_b must trigger a slash action"
    );
    let action = slash.unwrap();
    assert_eq!(
        action.amount_units, 250_000,
        "slash at 25% of 1_000_000 stake must yield 250_000 units"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn attestation_below_threshold_rejects_claim() {
    // 3-of-3 threshold; attestation carries only 1 signer index.
    let (_, pubkey) = test_keygen(3, 3).expect("keygen must succeed");
    let policy = ThresholdPolicy {
        threshold: 3,
        total: 3,
        public_key: pubkey,
    };

    let att = SignedAttestation {
        claim_id: "claim-below-threshold".into(),
        verdict: Verdict::Accept,
        signature_bytes: vec![0u8; 64],
        signer_indices: vec![0], // only 1 — below threshold of 3
    };

    let result = att.verify(&policy).expect("verify must not error");
    assert!(!result, "below-threshold attestation must not verify");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn gossiped_test_soaks_one_epoch_before_activation() {
    // 1. Generate 2-of-3 FROST keys and produce a valid attestation.
    let (packages, pubkey) = test_keygen(2, 3).expect("keygen must succeed");
    let policy = ThresholdPolicy {
        threshold: 2,
        total: 3,
        public_key: pubkey,
    };

    let claim_id = "claim-gossip-soak";
    let message = format!("{claim_id}:accept").into_bytes();
    let sig_bytes =
        test_sign(&policy, &packages, &message).expect("test_sign must succeed for 2-of-3");

    let attestation = SignedAttestation {
        claim_id: claim_id.into(),
        verdict: Verdict::Accept,
        signature_bytes: sig_bytes,
        signer_indices: vec![0, 1],
    };

    // Verify before gossiping.
    let verified = attestation.verify(&policy).expect("verify must not error");
    assert!(verified, "2-of-3 attestation must verify");

    // 2. Start at epoch 5; quarantine_epochs = 1 → activates at epoch 6.
    let gossip_cfg = RegressionGossipConfig {
        max_imports_per_peer_per_epoch: 10,
        quarantine_epochs: 1,
        current_epoch: 5,
    };
    let mut ingestor = RegressionGossipIngestor::new(policy, vec!["peer_x".into()], gossip_cfg);

    let publication = TestPublication {
        test_name: "test_soak".into(),
        test_body: "#[test] fn test_soak() { assert!(true); }".into(),
        source_claim_id: claim_id.into(),
        source_peer_id: "peer_x".into(),
        attestation,
    };

    // 3. Before epoch advances: entry must be quarantined.
    let outcome = ingestor.ingest(&publication);
    match &outcome {
        IngestOutcome::Quarantined { active_at_epoch } => {
            assert_eq!(
                *active_at_epoch, 6,
                "entry submitted at epoch 5 with quarantine_epochs=1 must activate at epoch 6; \
                 got active_at_epoch={active_at_epoch}"
            );
        }
        IngestOutcome::Rejected { reason } => {
            panic!("valid publication must not be rejected; reason: {reason}");
        }
    }

    // 4. A publication from a non-allowlisted peer must be rejected.
    let (packages2, pubkey2) = test_keygen(2, 3).expect("second keygen must succeed");
    let policy2 = ThresholdPolicy {
        threshold: 2,
        total: 3,
        public_key: pubkey2,
    };
    let claim_id2 = "claim-gossip-soak-2";
    let message2 = format!("{claim_id2}:accept").into_bytes();
    let sig_bytes2 =
        test_sign(&policy2, &packages2, &message2).expect("second test_sign must succeed");

    let attestation2 = SignedAttestation {
        claim_id: claim_id2.into(),
        verdict: Verdict::Accept,
        signature_bytes: sig_bytes2,
        signer_indices: vec![0, 1],
    };

    let gossip_cfg2 = RegressionGossipConfig {
        max_imports_per_peer_per_epoch: 10,
        quarantine_epochs: 1,
        current_epoch: 5,
    };
    // allowlist contains only "allowed_peer"; publication comes from "unknown_peer".
    let mut ingestor2 =
        RegressionGossipIngestor::new(policy2, vec!["allowed_peer".into()], gossip_cfg2);
    let pub2 = TestPublication {
        test_name: "test_soak_2".into(),
        test_body: "#[test] fn test_soak_2() { assert!(true); }".into(),
        source_claim_id: claim_id2.into(),
        source_peer_id: "unknown_peer".into(),
        attestation: attestation2,
    };
    let outcome2 = ingestor2.ingest(&pub2);
    assert!(
        matches!(outcome2, IngestOutcome::Rejected { .. }),
        "publication from non-allowlisted peer must be rejected; got: {outcome2:?}"
    );

    // 5. Rate limit: more than max_imports_per_peer_per_epoch in a single epoch is rejected.
    let (packages3, pubkey3) = test_keygen(2, 3).expect("third keygen must succeed");
    let policy3 = ThresholdPolicy {
        threshold: 2,
        total: 3,
        public_key: pubkey3.clone(),
    };
    let gossip_cfg3 = RegressionGossipConfig {
        max_imports_per_peer_per_epoch: 2,
        quarantine_epochs: 1,
        current_epoch: 10,
    };
    let mut ingestor3 =
        RegressionGossipIngestor::new(policy3.clone(), vec!["rate_peer".into()], gossip_cfg3);

    // First two publications within the limit must be quarantined.
    for i in 0..2u32 {
        let cid = format!("claim-rate-{i}");
        let msg = format!("{cid}:accept").into_bytes();
        let sig = test_sign(&policy3, &packages3, &msg).expect("sign must succeed");
        let att = SignedAttestation {
            claim_id: cid.clone(),
            verdict: Verdict::Accept,
            signature_bytes: sig,
            signer_indices: vec![0, 1],
        };
        let pub_i = TestPublication {
            test_name: format!("test_rate_{i}"),
            test_body: format!("#[test] fn test_rate_{i}() {{ assert!(true); }}"),
            source_claim_id: cid.clone(),
            source_peer_id: "rate_peer".into(),
            attestation: att,
        };
        let r = ingestor3.ingest(&pub_i);
        assert!(
            matches!(r, IngestOutcome::Quarantined { .. }),
            "publication {i} within rate limit must be quarantined; got: {r:?}"
        );
    }

    // Third publication (over the limit of 2) must be rejected.
    let cid_over = "claim-rate-over";
    let msg_over = format!("{cid_over}:accept").into_bytes();
    let sig_over = test_sign(&policy3, &packages3, &msg_over).expect("sign must succeed");
    let att_over = SignedAttestation {
        claim_id: cid_over.into(),
        verdict: Verdict::Accept,
        signature_bytes: sig_over,
        signer_indices: vec![0, 1],
    };
    let pub_over = TestPublication {
        test_name: "test_rate_over".into(),
        test_body: "#[test] fn test_rate_over() { assert!(true); }".into(),
        source_claim_id: cid_over.into(),
        source_peer_id: "rate_peer".into(),
        attestation: att_over,
    };
    let r_over = ingestor3.ingest(&pub_over);
    assert!(
        matches!(r_over, IngestOutcome::Rejected { .. }),
        "third publication must be rejected by rate limiter; got: {r_over:?}"
    );
}
