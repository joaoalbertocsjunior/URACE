//! End-to-end integration for urace-context.
//!
//! Exercises the full pipeline: sign → load_and_verify → assemble → detect
//! drift → revisions ledger → metrics. Each test is sub-linear in input
//! size and bounded in time.

use ed25519_dalek::{Signer, SigningKey};
use rand::rngs::OsRng;
use std::collections::BTreeMap;
use urace_authority::revocation::RevocationRegistry;
use urace_context::{
    assemble, canonical_bytes, detect_context_drift, load_and_verify, ByteBudget, ConcatDigest,
    ContextDocument, ContextDriftConfig, ContextDriftVerdict, ContextMetrics,
    ContextRevisionLedger, ContextScope, ContextSignature, Digest32, LoadInput, LoaderConfig,
    LoaderOutput, RealizedContext, SanitizeOptions, SignerId, TrustRoot, TypedBlock,
};

fn sign(sk: &SigningKey, canonical: &[u8]) -> ContextSignature {
    let s = sk.sign(canonical);
    ContextSignature {
        signer: SignerId(sk.verifying_key().to_bytes()),
        signature: s.to_bytes(),
    }
}

fn authorized_env() -> (
    SigningKey,
    LoaderConfig,
    ContextRevisionLedger,
    RevocationRegistry,
    ContextMetrics,
) {
    let sk = SigningKey::generate(&mut OsRng);
    let sid = SignerId(sk.verifying_key().to_bytes());
    let mut tr = TrustRoot::new();
    tr.authorize(ContextScope::Node, sid);
    tr.authorize(ContextScope::Product, sid);
    tr.authorize(ContextScope::Module, sid);
    let cfg = LoaderConfig::new(ByteBudget::defaults(), SanitizeOptions::strict(), tr);
    let ledger = ContextRevisionLedger::new([7u8; 32]).unwrap();
    (
        sk,
        cfg,
        ledger,
        RevocationRegistry::new(),
        ContextMetrics::new(),
    )
}

fn signed_input(sk: &SigningKey, scope: ContextScope, rev: u64) -> LoadInput {
    let doc = ContextDocument::new_unsigned(
        scope,
        "integration".into(),
        rev,
        rev,
        vec![
            TypedBlock::QualityFloorBps { bps: 250 },
            TypedBlock::MaxPlanLifetimeEpochs { epochs: 300 },
        ],
    );
    let bytes = canonical_bytes(&doc);
    let json = serde_json::to_string(&doc).unwrap();
    LoadInput {
        slot: scope,
        raw_bytes: json.into_bytes(),
        signature: Some(sign(sk, &bytes)),
    }
}

fn overlay_input() -> LoadInput {
    let doc = ContextDocument::new_unsigned(
        ContextScope::Overlay,
        "overlay".into(),
        1,
        1,
        vec![TypedBlock::RequiredTests {
            tests: vec!["smoke".into()],
        }],
    );
    LoadInput {
        slot: ContextScope::Overlay,
        raw_bytes: serde_json::to_string(&doc).unwrap().into_bytes(),
        signature: None,
    }
}

#[test]
fn four_scope_admission_then_prompt_assembly_is_byte_identical() {
    let (sk, cfg, mut ledger, revocation, metrics) = authorized_env();
    let out: LoaderOutput = load_and_verify(
        vec![
            signed_input(&sk, ContextScope::Node, 1),
            signed_input(&sk, ContextScope::Product, 1),
            signed_input(&sk, ContextScope::Module, 1),
            overlay_input(),
        ],
        &cfg,
        &mut ledger,
        &revocation,
        &metrics,
    )
    .unwrap();

    let p1 = assemble(
        out.node.as_ref(),
        out.product.as_ref(),
        out.module.as_ref(),
        out.overlay.as_ref(),
        &cfg.budget,
    )
    .unwrap();
    let p2 = assemble(
        out.node.as_ref(),
        out.product.as_ref(),
        out.module.as_ref(),
        out.overlay.as_ref(),
        &cfg.budget,
    )
    .unwrap();
    assert_eq!(p1.concat_digest, p2.concat_digest);
    assert_eq!(p1.aggregate_bytes, p2.aggregate_bytes);
    assert_eq!(p1.to_prompt_fragment(), p2.to_prompt_fragment());

    assert_eq!(metrics.load_ok.get(), 1);
    assert_eq!(ledger.entries().len(), 4);
}

#[test]
fn drift_detector_sees_matching_realized_context_as_clean() {
    let (sk, cfg, mut ledger, revocation, metrics) = authorized_env();
    let out = load_and_verify(
        vec![signed_input(&sk, ContextScope::Node, 1)],
        &cfg,
        &mut ledger,
        &revocation,
        &metrics,
    )
    .unwrap();
    let p = assemble(out.node.as_ref(), None, None, None, &cfg.budget).unwrap();
    let mut map: BTreeMap<ContextScope, Digest32> = BTreeMap::new();
    map.insert(
        ContextScope::Node,
        urace_context::canonical::digest_of_canonical(&p.node),
    );
    let realized = RealizedContext::new(map, p.concat_digest);
    let r = detect_context_drift(&p, &realized, &ContextDriftConfig::defaults());
    assert!(matches!(r.verdict, ContextDriftVerdict::Clean));
}

#[test]
fn ledger_verify_round_trips() {
    let (sk, cfg, mut ledger, revocation, metrics) = authorized_env();
    load_and_verify(
        vec![
            signed_input(&sk, ContextScope::Node, 1),
            signed_input(&sk, ContextScope::Product, 2),
        ],
        &cfg,
        &mut ledger,
        &revocation,
        &metrics,
    )
    .unwrap();
    ContextRevisionLedger::verify(&[7u8; 32], ledger.entries()).unwrap();
}

#[test]
fn revocation_after_admission_denies_next_revision() {
    let (sk, cfg, mut ledger, revocation, metrics) = authorized_env();
    load_and_verify(
        vec![signed_input(&sk, ContextScope::Node, 1)],
        &cfg,
        &mut ledger,
        &revocation,
        &metrics,
    )
    .unwrap();

    revocation.revoke_credential(&SignerId(sk.verifying_key().to_bytes()).to_hex());

    let err = load_and_verify(
        vec![signed_input(&sk, ContextScope::Node, 2)],
        &cfg,
        &mut ledger,
        &revocation,
        &metrics,
    )
    .unwrap_err();
    // Revocation is step 14, applied post-stage; whichever error variant the
    // pipeline surfaces, the admission is rejected.
    assert!(matches!(
        err,
        urace_context::ContextError::SignerRevoked { .. }
    ));
}

#[test]
fn prompt_fragment_is_deterministic_bytewise_across_runs() {
    let (sk, cfg, mut ledger, revocation, metrics) = authorized_env();
    let out = load_and_verify(
        vec![
            signed_input(&sk, ContextScope::Node, 1),
            signed_input(&sk, ContextScope::Product, 1),
        ],
        &cfg,
        &mut ledger,
        &revocation,
        &metrics,
    )
    .unwrap();
    let p = assemble(
        out.node.as_ref(),
        out.product.as_ref(),
        None,
        None,
        &cfg.budget,
    )
    .unwrap();
    assert_eq!(p.to_prompt_fragment(), p.to_prompt_fragment());
}

#[test]
fn concat_digest_mismatch_hard_denies() {
    let p = assemble(None, None, None, None, &ByteBudget::defaults()).unwrap();
    let realized = RealizedContext::new(BTreeMap::new(), ConcatDigest(Digest32([9u8; 32])));
    let r = detect_context_drift(&p, &realized, &ContextDriftConfig::defaults());
    assert!(matches!(r.verdict, ContextDriftVerdict::Deny { .. }));
}
