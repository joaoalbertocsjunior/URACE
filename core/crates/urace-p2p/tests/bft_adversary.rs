// BFT Byzantine adversary property tests (Item 23-A).
//
// Tests run with proptest — no network, no sleep.
// Features tested:
//  1. Honest majority always finalizes (proptest)
//  2. Equivocation detection — uses BftRound which has signature verification
//  3. Finality is monotonic
//  4. View-change selects next proposer

use proptest::prelude::*;
use urace_p2p::consensus::{
    consensus_threshold, select_canonical_fork, BftRound, ForkCandidate, SealVote, VoteCollector,
};

// ── Helper: generate a keypair and produce a valid signed vote ────────────────

fn make_keypair() -> (ed25519_dalek::SigningKey, String) {
    use rand::rngs::OsRng;
    let sk = ed25519_dalek::SigningKey::generate(&mut OsRng);
    let pk_hex = hex::encode(sk.verifying_key().as_bytes());
    (sk, pk_hex)
}

fn signed_vote(sk: &ed25519_dalek::SigningKey, pk_hex: &str, seal_hash: &str) -> SealVote {
    use ed25519_dalek::Signer;
    let mut msg = seal_hash.as_bytes().to_vec();
    msg.extend_from_slice(pk_hex.as_bytes());
    let sig = sk.sign(&msg);
    SealVote::new(pk_hex, seal_hash, hex::encode(sig.to_bytes()))
}

// ── Property 1: Honest majority always finalizes ─────────────────────────────
//
// Generate 3-10 peers; mark 0..floor(N/3)-1 as Byzantine (they submit no votes).
// Honest peers vote for the same seal_hash. Supermajority is reached when honest
// peers > 2/3 of total.

proptest! {
    #[test]
    fn honest_majority_always_finalizes(
        // n in [3, 10], byzantine in [0, floor(n/3) - 1]
        // We pick n first, then byzantine bounded below n/3.
        n in 3usize..=10usize,
        byz_frac in 0.0f64..1.0f64, // used to derive byzantine count
    ) {
        // Max Byzantine peers that still allow honest majority: floor(n/3) - 1
        // (strictly fewer than n/3 Byzantine)
        let max_byz = if n >= 3 { n / 3 } else { 0 };
        // If max_byz is 0 there are 0 Byzantine peers allowed
        let byzantine_count = if max_byz == 0 {
            0
        } else {
            (byz_frac * max_byz as f64) as usize
        };
        let honest_count = n - byzantine_count;
        let threshold = consensus_threshold(n);

        let vc = VoteCollector::new();
        for i in 0..honest_count {
            vc.add_vote(SealVote::new(
                format!("peer-{i}"),
                "agreed-hash",
                format!("sig-{i}"),
            ));
        }

        // Honest peers > 2/3 of n, so honest_count >= threshold
        prop_assert!(
            honest_count >= threshold,
            "honest={honest_count} should be >= threshold={threshold} for n={n}, byz={byzantine_count}"
        );
        prop_assert!(
            vc.is_finalized("agreed-hash", threshold),
            "should be finalized: votes={} threshold={threshold}",
            vc.vote_count("agreed-hash")
        );
    }
}

// ── Property 2: Equivocation detection ───────────────────────────────────────
//
// BftRound requires valid Ed25519 signatures. We generate real keypairs.

#[test]
fn equivocation_detected_and_both_votes_discarded() {
    let (sk, pk_hex) = make_keypair();
    let mut round = BftRound::new(5);

    let v1 = signed_vote(&sk, &pk_hex, "hash-A");
    let v2 = signed_vote(&sk, &pk_hex, "hash-B");

    // First vote accepted.
    round.add_vote(v1).expect("first vote should be accepted");
    // Second vote for a different hash → equivocation.
    let err = round.add_vote(v2).unwrap_err();
    assert!(
        matches!(err, urace_p2p::consensus::ConsensusError::Equivocation(_)),
        "expected Equivocation, got {err:?}"
    );

    // Both votes must be discarded from tally.
    assert_eq!(
        round.vote_count("hash-A"),
        0,
        "equivocating vote for hash-A must be discarded"
    );
    assert_eq!(
        round.vote_count("hash-B"),
        0,
        "equivocating vote for hash-B must be discarded"
    );

    // Evidence must be recorded.
    let ev = round
        .equivocation_evidence(&pk_hex)
        .expect("evidence should be recorded for the equivocating peer");
    assert_eq!(ev.len(), 2, "both votes should be in evidence");
}

// ── Property 3: Finality is monotonic ────────────────────────────────────────
//
// Once is_finalized returns true, adding more votes must not cause it to become
// false. We use the simpler VoteCollector (no signature requirement).

proptest! {
    #[test]
    fn finality_is_monotonic(
        extra_votes in 0usize..20usize,
    ) {
        // Network of 3, threshold = 2. Add 2 votes to finalize.
        let vc = VoteCollector::new();
        let threshold = consensus_threshold(3);

        vc.add_vote(SealVote::new("peer-0", "mono-hash", "sig0"));
        vc.add_vote(SealVote::new("peer-1", "mono-hash", "sig1"));

        // Must be finalized now.
        prop_assert!(vc.is_finalized("mono-hash", threshold));

        // Add more votes — must remain finalized.
        for i in 2..2 + extra_votes {
            vc.add_vote(SealVote::new(format!("peer-{i}"), "mono-hash", format!("sig{i}")));
            prop_assert!(
                vc.is_finalized("mono-hash", threshold),
                "finality must be monotonic after {i} extra votes"
            );
        }
    }
}

// ── Property 4: View-change selects next proposer ────────────────────────────

#[test]
fn view_change_selects_next_proposer() {
    // Sorted peers: ["alice", "bob", "charlie"]
    let peers = vec!["charlie".to_owned(), "alice".to_owned(), "bob".to_owned()];
    let mut round = BftRound::new(3);
    assert_eq!(round.view, 0);

    let p0 = round.current_proposer(&peers);
    assert_eq!(p0, "alice"); // view 0 → index 0 of sorted list

    let p1 = round.advance_view(&peers);
    assert_eq!(round.view, 1);
    assert_eq!(p1, "bob"); // view 1 → index 1

    let p2 = round.advance_view(&peers);
    assert_eq!(round.view, 2);
    assert_eq!(p2, "charlie"); // view 2 → index 2

    // Wraps around
    let p3 = round.advance_view(&peers);
    assert_eq!(round.view, 3);
    assert_eq!(p3, "alice"); // view 3 % 3 = 0
}

proptest! {
    #[test]
    fn view_change_proposer_cycles_through_sorted_list(
        n_views in 1usize..20usize,
    ) {
        let mut peers: Vec<String> = (0..4).map(|i| format!("peer-{i:02}")).collect();
        let sorted_peers: Vec<String> = {
            let mut s = peers.clone();
            s.sort();
            s
        };
        let mut round = BftRound::new(4);

        for i in 0..n_views {
            let proposer = round.advance_view(&peers);
            let expected = &sorted_peers[(i + 1) % sorted_peers.len()];
            prop_assert_eq!(
                &proposer,
                expected,
                "view {} -> expected proposer '{}', got '{}'",
                round.view,
                expected,
                proposer
            );
        }
        let _ = peers.sort(); // suppress unused warning
    }
}

// ── Additional: fork selection property ──────────────────────────────────────

proptest! {
    #[test]
    fn fork_selection_always_picks_highest_row_count(
        row_counts in prop::collection::vec(0usize..10000usize, 1..8),
    ) {
        let forks: Vec<ForkCandidate> = row_counts.iter().enumerate().map(|(i, &rc)| ForkCandidate {
            seal_hash: format!("{:04}", i),
            row_count: rc,
            proposer_peer_id: format!("p{i}"),
        }).collect();

        let winner = select_canonical_fork(&forks).expect("non-empty list must return Some");
        let max_rc = *row_counts.iter().max().unwrap();
        prop_assert_eq!(winner.row_count, max_rc, "winner row_count must equal max {}", max_rc);
    }
}
