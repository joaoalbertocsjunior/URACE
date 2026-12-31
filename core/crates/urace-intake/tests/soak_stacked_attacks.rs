//! Phase 0d.24 — Stacked-attack soak suite.
//!
//! Each scenario exercises *multiple* adversarial pressures at once
//! (paraphrase fuzz + dedup + divergent quorum + collateral drain +
//! reject-policy escalation + conformance invariant check). Every
//! scenario must terminate in a classified outcome; counters must stay
//! monotone; the ledger chain must replay byte-identical post-soak.

use std::collections::BTreeMap;
use urace_intake::conformance::{
    run_property_fuzz, step as conformance_step, ModelAction, ModelState, PipelineOutcome,
    RejectReason,
};
use urace_intake::disambiguation::{
    AmbiguityReason, DisambiguationOutcome, DisambiguationQueue, DisambiguationRequest,
};
use urace_intake::economic_gate::{
    compute_parse_cost, CollateralBucket, ParseCostConfig, ParsePriceInput,
};
use urace_intake::goal_spec::{GoalSpec, GOAL_SPEC_VERSION};
use urace_intake::intent_ledger::{IntentLedger, IntentLedgerError, DEFAULT_DEDUP_WINDOW};
use urace_intake::paraphrase_fuzzer::{detect_fragility, ParaphraseConfig, ParaphraseParser};
use urace_intake::reject_policy::{
    GovernedRejectVariant, RejectPolicyGate, RejectPolicyUpdate, RejectRouting,
};
use urace_intake::splitter::CandidateIntent;
use urace_intake::verb_catalog::{catalog_v1_hash, GovernanceSigner, VerbId};

use ed25519_dalek::{Signer, SigningKey};

/// Deterministic parser for the fragility soak: strip zero-widths,
/// lowercase, collapse whitespace. Synonym / duplicate variants still
/// drift (no canonicalization of tokens).
struct SoakParser;

impl ParaphraseParser for SoakParser {
    fn canonicalize(&self, prompt: &str) -> Result<Vec<u8>, String> {
        let s: String = prompt
            .chars()
            .filter(|c| *c != '\u{200B}')
            .collect::<String>()
            .to_lowercase();
        let mut out = String::with_capacity(s.len());
        let mut prev_space = false;
        for c in s.trim().chars() {
            if c.is_whitespace() {
                if !prev_space {
                    out.push(' ');
                }
                prev_space = true;
            } else {
                out.push(c);
                prev_space = false;
            }
        }
        Ok(out.into_bytes())
    }
}

fn mk_goal(verb: VerbId, nonce_byte: u8, epoch: u64) -> GoalSpec {
    GoalSpec {
        goal_spec_version: GOAL_SPEC_VERSION,
        catalog_hash: hex::encode(catalog_v1_hash()),
        verb,
        scope: "implementation".into(),
        title: "soak".into(),
        reason: None,
        args: BTreeMap::new(),
        confirm_token: Some("tok".into()),
        nonce: hex::encode([nonce_byte; 16]),
        epoch,
    }
}

fn mk_signer(id: &str) -> (SigningKey, GovernanceSigner) {
    let sk = SigningKey::from_bytes(&[id.len() as u8; 32]);
    let gs = GovernanceSigner {
        key_id: id.into(),
        public_key: sk.verifying_key(),
    };
    (sk, gs)
}

#[test]
fn soak_a_paraphrase_plus_ledger_dedup() {
    let mut ledger = IntentLedger::new([0x77u8; 32], 0, DEFAULT_DEDUP_WINDOW);
    let cfg = ParaphraseConfig {
        mutations_per_prompt: 32,
        seed: 0xC0FF_EE42,
    };
    let report = detect_fragility("mint 10 UCR for auditor", &SoakParser, &cfg).expect("ok");
    assert_eq!(report.variants.len(), 32);
    // Admit one GoalSpec per unique variant nonce; dedup should allow
    // all 32 (different nonces) and reject the one replay.
    let mut admitted = 0u64;
    for (i, _v) in report.variants.iter().enumerate() {
        let g = mk_goal(VerbId::AuthorityResolve, (i as u8).wrapping_add(1), 0);
        match ledger.admit(g) {
            Ok(_) => admitted = admitted.saturating_add(1),
            Err(e) => panic!("unexpected admit failure: {:?}", e),
        }
    }
    assert_eq!(admitted, 32);
    assert_eq!(ledger.seq(), 32);
    // Replay the first nonce — must trip DuplicateNonce.
    let g = mk_goal(VerbId::AuthorityResolve, 1, 0);
    let err = ledger.admit(g).unwrap_err();
    assert!(matches!(err, IntentLedgerError::DuplicateNonce { .. }));
}

#[test]
fn soak_b_reject_policy_stacking_over_all_reasons() {
    let (sk, gs) = mk_signer("sig-a");
    let gate = RejectPolicyGate::new(vec![gs], 1);
    // Governance admits only the two low-sensitivity variants; the rest
    // must escalate.
    let mut u = RejectPolicyUpdate {
        new_version: 1,
        new_allowed: [
            GovernedRejectVariant::ScopeStraddle,
            GovernedRejectVariant::DuplicateNonce,
        ]
        .into_iter()
        .collect(),
        signatures: BTreeMap::new(),
    };
    let h = u.update_hash();
    u.signatures
        .insert("sig-a".into(), sk.sign(&h).to_bytes().to_vec());
    gate.apply(u).expect("ok");

    let all = [
        RejectReason::CatalogMismatch,
        RejectReason::ScopeStraddle,
        RejectReason::CompositionExcess,
        RejectReason::TtlExpired,
        RejectReason::DuplicateNonce,
        RejectReason::QuorumDivergent,
        RejectReason::DryRunFailed,
        RejectReason::UnknownVerb,
        RejectReason::BlockedVerb,
    ];
    let mut surfaced = 0u32;
    let mut escalated = 0u32;
    for r in all {
        match gate.classify(r) {
            RejectRouting::Surface => surfaced += 1,
            RejectRouting::EscalateToGovernance => escalated += 1,
        }
    }
    assert_eq!(surfaced, 2);
    assert_eq!(escalated, 7);
}

#[test]
fn soak_c_conformance_fuzz_four_seeds_two_thousand_steps_each() {
    for seed in [1u64, 42, 999, 0xDEAD_BEEF] {
        let final_state =
            run_property_fuzz(ModelState::new(10), seed, 2000).expect("no invariant break");
        let total = final_state
            .admitted_count
            .saturating_add(final_state.rejected_count)
            .saturating_add(final_state.ambiguous_count);
        assert!(total > 0, "seed {seed} produced zero outcomes");
        assert!(
            final_state.current_epoch <= 2000,
            "seed {seed} epoch out of bound"
        );
    }
}

#[test]
fn soak_d_collateral_drain_under_adversarial_load() {
    let cfg = ParseCostConfig::default();
    let input = ParsePriceInput {
        fragment_count: 4,
        max_args_depth: 3,
        total_args_bytes: 1024,
        quorum_divergent: true,
    };
    let per_parse = compute_parse_cost(&cfg, &input);
    let mut bucket = CollateralBucket::new("peer-x", per_parse * 100, u64::MAX, 0, 0);
    let mut charged = 0u64;
    let mut starved = 0u64;
    for _ in 0..1000 {
        match bucket.charge(per_parse) {
            Ok(()) => charged = charged.saturating_add(1),
            Err(_) => starved = starved.saturating_add(1),
        }
    }
    assert_eq!(charged, 100);
    assert_eq!(starved, 900);
    assert_eq!(bucket.available(), 0);
}

#[test]
fn soak_e_disambiguation_burst_half_resolves_half_expires() {
    let mut q = DisambiguationQueue::new();
    let candidates = vec![CandidateIntent {
        goal_spec: mk_goal(VerbId::AuthorityResolve, 1, 0),
        start: 0,
        end: 10,
    }];
    for i in 0..500u64 {
        let expiry = if i % 2 == 0 { 10 } else { 1000 };
        q.enqueue(DisambiguationRequest {
            request_id: format!("req-{i:03}"),
            prompt: format!("prompt {i}"),
            candidates: candidates.clone(),
            reason: AmbiguityReason::QuorumDivergent {
                fields: vec!["verb".into()],
            },
            expiry_epoch: expiry,
        })
        .expect("ok");
    }
    assert_eq!(q.pending_count(), 500);
    // Advance epoch past half the requests' expiry.
    let purged = q.purge_expired(50);
    assert_eq!(purged.len(), 250);
    assert_eq!(q.pending_count(), 250);
    // Resolve the remaining half.
    for i in (1..500u64).step_by(2) {
        q.resolve(
            &format!("req-{i:03}"),
            DisambiguationOutcome::Chosen(0),
            100,
        )
        .expect("ok");
    }
    assert_eq!(q.pending_count(), 0);
    assert_eq!(q.resolved_count(), 250);
    assert_eq!(q.expired_count(), 250);
}

#[test]
fn soak_f_stacked_fragility_plus_conformance_plus_reject_policy() {
    let cfg = ParaphraseConfig {
        mutations_per_prompt: 16,
        seed: 0xA11C_E777,
    };
    let fragility =
        detect_fragility("burn 5 UCR from peer", &SoakParser, &cfg).expect("ok");
    assert_eq!(fragility.variants_tested, 16);

    // Drive the conformance model with an action per variant, mapping
    // paraphrase index into a reject/admit pattern.
    let mut s = ModelState::new(10);
    for (i, _v) in fragility.variants.iter().enumerate() {
        let action = match i % 5 {
            0 => ModelAction::SubmitClean { nonce: i as u64 },
            1 => ModelAction::SubmitScopeStraddle,
            2 => ModelAction::SubmitCompositionExcess,
            3 => ModelAction::SubmitQuorumDivergent { candidates: 3 },
            _ => ModelAction::SubmitBlockedVerb,
        };
        let (n, outcome) = conformance_step(&s, action).expect("invariant ok");
        assert!(outcome.is_terminal());
        s = n;
    }
    assert!(s.admitted_count + s.rejected_count + s.ambiguous_count >= 16);

    // Governance admits only ScopeStraddle; verify each variant routes
    // consistently.
    let (sk, gs) = mk_signer("sig-a");
    let gate = RejectPolicyGate::new(vec![gs], 1);
    let mut u = RejectPolicyUpdate {
        new_version: 1,
        new_allowed: [GovernedRejectVariant::ScopeStraddle].into_iter().collect(),
        signatures: BTreeMap::new(),
    };
    let h = u.update_hash();
    u.signatures
        .insert("sig-a".into(), sk.sign(&h).to_bytes().to_vec());
    gate.apply(u).expect("ok");
    assert_eq!(
        gate.classify(RejectReason::ScopeStraddle),
        RejectRouting::Surface
    );
    assert_eq!(
        gate.classify(RejectReason::CompositionExcess),
        RejectRouting::EscalateToGovernance
    );
}

#[test]
fn soak_g_ledger_chain_byte_identical_after_full_soak() {
    let key = [0xABu8; 32];
    let mut ledger_a = IntentLedger::new(key, 0, DEFAULT_DEDUP_WINDOW);
    let mut ledger_b = IntentLedger::new(key, 0, DEFAULT_DEDUP_WINDOW);
    for i in 0..50u8 {
        let g = mk_goal(VerbId::AuthorityResolve, i.wrapping_add(1), 0);
        ledger_a.admit(g.clone()).expect("ok");
        ledger_b.admit(g).expect("ok");
    }
    assert_eq!(ledger_a.chain_head(), ledger_b.chain_head());
    assert_eq!(ledger_a.seq(), ledger_b.seq());
    assert_eq!(ledger_a.entries().len(), 50);
    for (a, b) in ledger_a.entries().iter().zip(ledger_b.entries().iter()) {
        assert_eq!(a.chain_hash_hex, b.chain_hash_hex);
        assert_eq!(a.payload_hash_hex, b.payload_hash_hex);
    }
}

#[test]
fn soak_h_cross_epoch_dedup_window_boundary() {
    let mut ledger = IntentLedger::new([0x11u8; 32], 0, DEFAULT_DEDUP_WINDOW);
    let g0 = mk_goal(VerbId::AuthorityResolve, 7, 0);
    ledger.admit(g0).expect("ok");
    // Advance past the dedup window — old nonces must be purged so the
    // same nonce at a fresh epoch admits.
    ledger
        .advance_epoch(DEFAULT_DEDUP_WINDOW + 5)
        .expect("ok");
    let g_fresh = mk_goal(VerbId::AuthorityResolve, 7, DEFAULT_DEDUP_WINDOW + 5);
    ledger.admit(g_fresh).expect("ok");
    assert_eq!(ledger.seq(), 2);
}

#[test]
fn soak_i_termination_guarantee_over_all_action_variants() {
    // Every action variant on an empty model must terminate.
    let actions = [
        ModelAction::SubmitClean { nonce: 1 },
        ModelAction::SubmitStaleCatalog,
        ModelAction::SubmitScopeStraddle,
        ModelAction::SubmitCompositionExcess,
        ModelAction::SubmitExpiredTtl {
            nonce: 2,
            epoch_at_submit: 0,
        },
        ModelAction::SubmitDuplicate { nonce: 3 },
        ModelAction::SubmitQuorumDivergent { candidates: 2 },
        ModelAction::SubmitDryRunFail,
        ModelAction::SubmitUnknownVerb,
        ModelAction::SubmitBlockedVerb,
        ModelAction::AdvanceEpoch,
    ];
    for a in actions {
        let s = ModelState::new(5);
        let (_, outcome) = conformance_step(&s, a).expect("ok");
        assert!(matches!(
            outcome,
            PipelineOutcome::Admitted { .. }
                | PipelineOutcome::Rejected(_)
                | PipelineOutcome::Ambiguous { .. }
        ));
    }
}
