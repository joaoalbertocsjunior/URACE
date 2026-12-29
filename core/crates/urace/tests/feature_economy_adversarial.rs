//! Sprint 173 — Adversarial proofs for the fragment/set security model.
//!
//! Each test attempts a known attack path and asserts the system rejects it.
//! These tests make the security invariants falsifiable: a refactor that
//! weakens a constraint will break the corresponding test here.

use std::sync::Arc;
use urace_exchange::{
    build_set, fragment_atom, prove_availability, reconstruct_atom_gated, verify_availability,
    FeatureEquityLedger, FragmentError, FragmentStore, ReassemblyKey, SetEquityLedger,
    ShardCommitment,
};
use urace_settlement::payment_proof::PaymentProof;
use urace_work::work_market::WorkMarket;
use urace_work::work_policy::WorkPolicy;

fn open_market() -> Arc<WorkMarket> {
    Arc::new(WorkMarket::new(WorkPolicy {
        require_authority_check: false,
        governance_budget_threshold: i64::MAX,
        max_budget_ucr: i64::MAX,
        ..WorkPolicy::default()
    }))
}

// ── Gap 1: reconstruct without valid equity key ───────────────────────────────

/// Fabricating a `ReassemblyKey` (wrong `key_bytes`) must be rejected.
///
/// An attacker who never called `acquire()` cannot reconstruct a fragment:
/// `reconstruct_atom_gated()` checks the HMAC signature on the key and rejects
/// any key that was not issued by the legitimate ledger instance.
#[test]
fn reconstruct_without_equity_is_rejected() {
    let data = b"secret-atom-data";
    let frags = fragment_atom("atom-secret", data, 5, 3);

    // Fabricate a key with zeroed key_bytes — a key never issued by acquire(),
    // which always derives a non-zero HMAC. The zeroed key is the canonical
    // "no equity acquired" sentinel rejected by reconstruct_atom_gated().
    let fake_key = ReassemblyKey {
        atom_id: "atom-secret".to_owned(),
        key_bytes: [0u8; 32],
        issued_at: 0,
    };

    let enough_frags: Vec<_> = frags.into_iter().take(3).collect();
    let result = reconstruct_atom_gated(&enough_frags, &fake_key);

    assert!(
        matches!(result, Err(FragmentError::InvalidKey { .. })),
        "fabricated key must be rejected with InvalidKey, got {result:?}"
    );
}

// ── Gap 2: partial shard set — below threshold ────────────────────────────────

/// A borrower with a valid key but fewer shards than the threshold cannot
/// reconstruct. `ThresholdNotMet` is returned when shard count < threshold.
#[test]
fn partial_shard_reconstruction_blocked() {
    let ledger = Arc::new(FeatureEquityLedger::new());
    let data = b"threshold-test-data";
    // 5 shards, threshold 3: need ≥3 to reconstruct.
    let frags = fragment_atom("atom-thresh", data, 5, 3);

    // Acquire equity to get a valid key.
    let key = ledger.acquire("atom-thresh", "borrower-t", 100).unwrap();

    // Hand only 2 shards (below threshold of 3).
    let too_few: Vec<_> = frags.into_iter().take(2).collect();
    let result = reconstruct_atom_gated(&too_few, &key);

    assert!(
        matches!(
            result,
            Err(FragmentError::ThresholdNotMet { have: 2, need: 3 })
        ),
        "below-threshold shard count must return ThresholdNotMet, got {result:?}"
    );
}

// ── Gap 3: set borrow partial failure + rollback ──────────────────────────────

/// When one atom in a set cannot be borrowed (at equity cap), all previously
/// borrowed atoms in the same set must be released — the borrower ends with
/// zero balance on every atom in the set.
#[test]
fn set_borrow_partial_failure_rollbacks_all() {
    let ledger = Arc::new(FeatureEquityLedger::new());
    let market = open_market();
    let sel = SetEquityLedger::new(Arc::clone(&ledger), Arc::clone(&market));

    // Fill atom-adv-fail to max capacity (10,000 bp) for the attacker directly.
    // Per-holder cap: attacker at 10,000 bp cannot acquire further units.
    ledger.acquire("atom-adv-fail", "attacker", 10_000).unwrap();

    let set = build_set(
        vec!["atom-adv-ok".to_owned(), "atom-adv-fail".to_owned()],
        "adversarial-set",
    );

    let proof = PaymentProof::Solo {
        nonce: "adv-solo".into(),
    };
    let err = sel.borrow_set(&set, "attacker", &proof, 1).unwrap_err();
    assert!(
        matches!(err, urace_exchange::SetBorrowError::AtomBorrowFailed { ref atom_id, .. }
            if atom_id == "atom-adv-fail"),
        "expected AtomBorrowFailed for atom-adv-fail, got {err:?}"
    );

    // atom-adv-ok must have been rolled back.
    assert_eq!(
        ledger.balance("atom-adv-ok", "attacker"),
        0,
        "successfully-borrowed atom must be rolled back after partial set failure"
    );
}

// ── Gap 4: availability proof spoofing ───────────────────────────────────────

/// A node that fabricates shard commitments cannot pass `verify_availability`.
///
/// `verify_availability` checks that every expected fragment ID is present
/// with a non-empty commitment string. An attacker supplying commitments for
/// *different* fragment IDs (not the expected ones) must be rejected.
#[test]
fn availability_proof_spoof_rejected() {
    let data = b"availability-test";
    let frags = fragment_atom("atom-avail", data, 3, 2);

    // Compute real commitments for the real shards.
    let real_commitments = prove_availability(&frags);
    let expected_ids: Vec<String> = real_commitments
        .iter()
        .map(|c| c.fragment_id.clone())
        .collect();

    // Real proof verifies.
    assert!(
        verify_availability(&real_commitments, &expected_ids),
        "genuine commitments must pass verification"
    );

    // Fabricate commitments: wrong fragment IDs (attacker controls different shards).
    let spoofed: Vec<ShardCommitment> = expected_ids
        .iter()
        .enumerate()
        .map(|(i, _)| ShardCommitment {
            fragment_id: format!("wrong-fragment-id-{i}"),
            commitment: "aabbcc".to_owned(),
        })
        .collect();

    assert!(
        !verify_availability(&spoofed, &expected_ids),
        "spoofed commitments with wrong fragment IDs must fail verification"
    );
}
