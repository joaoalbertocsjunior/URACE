//! R-6: Consensus — port of `consensus.py`.
//!
//! Invariants:
//! - Supermajority = strict ceil(2N/3) — no single peer may determine outcome.
//! - `is_finalized` requires distinct peer votes on the SAME seal_hash.
//! - Vote deduplication: each peer_id may cast at most one vote per seal_hash.

use dashmap::DashMap;
use ed25519_dalek::Verifier;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;

fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Returns the strict supermajority threshold for a network of `network_size` peers.
///
/// Definition: max(2, ceil(2 * N / 3)).
/// A single peer can NEVER be a quorum — minimum is always 2.
pub fn consensus_threshold(network_size: usize) -> usize {
    if network_size == 0 {
        return 2;
    }
    // ceil(2*N/3) = (2*N + 2) / 3 in integer arithmetic
    let supermajority = (2 * network_size).div_ceil(3);
    supermajority.max(2)
}

/// A proposal to seal a ledger state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SealProposal {
    pub schema: String,
    pub seal_hash: String,
    pub row_count: usize,
    pub head_sha: String,
    pub proposed_at: f64,
    pub proposer_peer_id: String,
}

impl SealProposal {
    pub fn new(
        seal_hash: impl Into<String>,
        row_count: usize,
        head_sha: impl Into<String>,
        proposer_peer_id: impl Into<String>,
    ) -> Self {
        SealProposal {
            schema: "urace-consensus-v1".into(),
            seal_hash: seal_hash.into(),
            row_count,
            head_sha: head_sha.into(),
            proposed_at: now_secs(),
            proposer_peer_id: proposer_peer_id.into(),
        }
    }
}

/// A signed vote for a seal proposal.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SealVote {
    pub peer_id: String,
    pub seal_hash: String,
    pub voted_at: f64,
    pub signature_hex: String,
}

impl SealVote {
    pub fn new(
        peer_id: impl Into<String>,
        seal_hash: impl Into<String>,
        signature_hex: impl Into<String>,
    ) -> Self {
        SealVote {
            peer_id: peer_id.into(),
            seal_hash: seal_hash.into(),
            voted_at: now_secs(),
            signature_hex: signature_hex.into(),
        }
    }
}

/// Collects votes per seal_hash and determines finalization.
///
/// Each peer may vote at most once per seal_hash (deduplication enforced).
/// Finalization requires strict supermajority of distinct peer votes.
pub struct VoteCollector {
    /// seal_hash → (peer_id → vote)
    votes: DashMap<String, HashMap<String, SealVote>>,
    /// seal_hash → timestamp when it first reached threshold
    finalized_timestamps: DashMap<String, f64>,
}

impl VoteCollector {
    pub fn new() -> Self {
        VoteCollector {
            votes: DashMap::new(),
            finalized_timestamps: DashMap::new(),
        }
    }

    /// Add a vote after verifying its Ed25519 signature.
    ///
    /// SEC-3 (CON-01): only verified votes are counted toward quorum.
    /// The signed message is `seal_hash.as_bytes() || peer_id.as_bytes()`.
    /// `peer_id` must be a 64-hex-char Ed25519 verifying key.
    ///
    /// Returns `Err(ConsensusError::InvalidSignature)` when verification fails.
    /// Silently drops duplicate votes from the same peer_id on success.
    pub fn add_vote(&self, vote: SealVote) -> Result<(), ConsensusError> {
        // Verify signature before accepting the vote.
        Self::verify_vote_signature(&vote)?;
        let mut bucket = self.votes.entry(vote.seal_hash.clone()).or_default();
        // Each peer may cast at most one vote per seal_hash.
        bucket.entry(vote.peer_id.clone()).or_insert(vote);
        Ok(())
    }

    fn verify_vote_signature(vote: &SealVote) -> Result<(), ConsensusError> {
        let sig_bytes = hex::decode(&vote.signature_hex)
            .map_err(|_| ConsensusError::InvalidSignature(vote.peer_id.clone()))?;
        let pubkey_bytes = hex::decode(&vote.peer_id)
            .map_err(|_| ConsensusError::InvalidSignature(vote.peer_id.clone()))?;
        if pubkey_bytes.len() != 32 {
            return Err(ConsensusError::InvalidSignature(vote.peer_id.clone()));
        }
        let pubkey_arr: [u8; 32] = pubkey_bytes
            .try_into()
            .map_err(|_| ConsensusError::InvalidSignature(vote.peer_id.clone()))?;
        let verifying_key = ed25519_dalek::VerifyingKey::from_bytes(&pubkey_arr)
            .map_err(|_| ConsensusError::InvalidSignature(vote.peer_id.clone()))?;
        if sig_bytes.len() != 64 {
            return Err(ConsensusError::InvalidSignature(vote.peer_id.clone()));
        }
        let sig_arr: [u8; 64] = sig_bytes
            .try_into()
            .map_err(|_| ConsensusError::InvalidSignature(vote.peer_id.clone()))?;
        let signature = ed25519_dalek::Signature::from_bytes(&sig_arr);
        let mut msg = vote.seal_hash.as_bytes().to_vec();
        msg.extend_from_slice(vote.peer_id.as_bytes());
        verifying_key
            .verify(&msg, &signature)
            .map_err(|_| ConsensusError::InvalidSignature(vote.peer_id.clone()))
    }

    /// Returns the number of distinct peers that have voted for `seal_hash`.
    pub fn vote_count(&self, seal_hash: &str) -> usize {
        self.votes.get(seal_hash).map(|b| b.len()).unwrap_or(0)
    }

    /// Returns true iff `seal_hash` has received at least `threshold` distinct peer votes.
    ///
    /// Invariant: threshold must be derived from `consensus_threshold(network_size)`.
    /// A single peer MUST NOT be able to cause finalization (threshold ≥ 2 always).
    pub fn is_finalized(&self, seal_hash: &str, threshold: usize) -> bool {
        // Enforce minimum threshold to prevent single-peer determination.
        let effective_threshold = threshold.max(2);
        let count = self.vote_count(seal_hash);
        let finalized = count >= effective_threshold;
        if finalized {
            // Record timestamp on first finalization.
            self.finalized_timestamps
                .entry(seal_hash.to_string())
                .or_insert_with(now_secs);
        }
        finalized
    }

    /// Returns the timestamp when `seal_hash` was first finalized, if ever.
    pub fn finalized_at(&self, seal_hash: &str) -> Option<f64> {
        self.finalized_timestamps.get(seal_hash).map(|v| *v)
    }

    /// Returns all votes for a given seal_hash.
    pub fn votes_for(&self, seal_hash: &str) -> Vec<SealVote> {
        self.votes
            .get(seal_hash)
            .map(|b| b.values().cloned().collect())
            .unwrap_or_default()
    }

    /// Returns all distinct peer_ids that voted for `seal_hash`.
    pub fn voters_for(&self, seal_hash: &str) -> HashSet<String> {
        self.votes
            .get(seal_hash)
            .map(|b| b.keys().cloned().collect())
            .unwrap_or_default()
    }
}

impl Default for VoteCollector {
    fn default() -> Self {
        Self::new()
    }
}

// ── M23 — Fork selection after partition ─────────────────────────────────────

/// A candidate fork, characterised by its tip hash and the number of committed rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForkCandidate {
    pub seal_hash: String,
    pub row_count: usize,
    pub proposer_peer_id: String,
}

/// Select the canonical fork from a set of candidates after a network partition.
///
/// **Rule**: choose the candidate with the highest `row_count` (longest chain).
/// Tie-breaking: lexicographically smallest `seal_hash` (deterministic).
/// Returns `None` if `candidates` is empty.
pub fn select_canonical_fork(candidates: &[ForkCandidate]) -> Option<&ForkCandidate> {
    candidates.iter().max_by(|a, b| {
        a.row_count
            .cmp(&b.row_count)
            .then_with(|| b.seal_hash.cmp(&a.seal_hash)) // smaller hash wins tie
    })
}

// ── 19-C: BFT Consensus round ─────────────────────────────────────────────────

/// Errors from BFT round operations.
#[derive(Debug, Error, PartialEq, Eq, Clone)]
pub enum ConsensusError {
    #[error("invalid or missing signature from peer {0}")]
    InvalidSignature(String),
    #[error("equivocation detected: peer {0} voted for two different seal hashes")]
    Equivocation(String),
    #[error("duplicate vote from peer {0}")]
    DuplicateVote(String),
}

/// Timeout for a consensus round view before triggering a view-change.
pub const ROUND_TIMEOUT_SECS: u64 = 10;

/// A single BFT consensus round.
///
/// Tracks signed votes for seal proposals, detects equivocation, and enforces
/// supermajority finality. Supports view-change via `advance_view()`.
pub struct BftRound {
    /// Current view number (starts at 0, incremented by view-change).
    pub view: u64,
    /// seal_hash → (peer_id → vote). Only verified votes are stored.
    votes: HashMap<String, HashMap<String, SealVote>>,
    /// peer_id → all votes cast (for equivocation detection).
    equivocation_evidence: HashMap<String, Vec<SealVote>>,
    /// Whether supermajority finality has been reached.
    pub finalized: bool,
    /// Total number of peers in the network (used for supermajority calculation).
    network_size: usize,
}

impl BftRound {
    /// Create a new BFT round for a network of `network_size` peers.
    pub fn new(network_size: usize) -> Self {
        BftRound {
            view: 0,
            votes: HashMap::new(),
            equivocation_evidence: HashMap::new(),
            finalized: false,
            network_size,
        }
    }

    /// Add a signed vote to the round.
    ///
    /// Verifies the Ed25519 signature. The signed message is
    /// `seal_hash.as_bytes()` concatenated with `peer_id.as_bytes()`.
    /// `peer_id` must be a 64-hex-char Ed25519 verifying key.
    ///
    /// Returns `Err(ConsensusError::InvalidSignature)` when verification fails.
    /// Returns `Err(ConsensusError::Equivocation)` when the peer votes for two
    /// different seal_hashes — both votes are discarded.
    pub fn add_vote(&mut self, vote: SealVote) -> Result<(), ConsensusError> {
        self.verify_signature(&vote)?;

        // Equivocation check.
        let evidence = self
            .equivocation_evidence
            .entry(vote.peer_id.clone())
            .or_default();
        if let Some(prior) = evidence.first() {
            if prior.seal_hash != vote.seal_hash {
                evidence.push(vote.clone());
                for bucket in self.votes.values_mut() {
                    bucket.remove(&vote.peer_id);
                }
                return Err(ConsensusError::Equivocation(vote.peer_id));
            }
            if evidence.iter().any(|v| v.seal_hash == vote.seal_hash) {
                return Err(ConsensusError::DuplicateVote(vote.peer_id));
            }
        }
        evidence.push(vote.clone());

        let bucket = self.votes.entry(vote.seal_hash.clone()).or_default();
        bucket.entry(vote.peer_id.clone()).or_insert(vote);

        self.check_finality();
        Ok(())
    }

    fn verify_signature(&self, vote: &SealVote) -> Result<(), ConsensusError> {
        let sig_bytes = hex::decode(&vote.signature_hex)
            .map_err(|_| ConsensusError::InvalidSignature(vote.peer_id.clone()))?;
        let pubkey_bytes = hex::decode(&vote.peer_id)
            .map_err(|_| ConsensusError::InvalidSignature(vote.peer_id.clone()))?;
        if pubkey_bytes.len() != 32 {
            return Err(ConsensusError::InvalidSignature(vote.peer_id.clone()));
        }
        let pubkey_arr: [u8; 32] = pubkey_bytes
            .try_into()
            .map_err(|_| ConsensusError::InvalidSignature(vote.peer_id.clone()))?;
        let verifying_key = ed25519_dalek::VerifyingKey::from_bytes(&pubkey_arr)
            .map_err(|_| ConsensusError::InvalidSignature(vote.peer_id.clone()))?;
        if sig_bytes.len() != 64 {
            return Err(ConsensusError::InvalidSignature(vote.peer_id.clone()));
        }
        let sig_arr: [u8; 64] = sig_bytes
            .try_into()
            .map_err(|_| ConsensusError::InvalidSignature(vote.peer_id.clone()))?;
        let signature = ed25519_dalek::Signature::from_bytes(&sig_arr);
        let mut msg = vote.seal_hash.as_bytes().to_vec();
        msg.extend_from_slice(vote.peer_id.as_bytes());
        verifying_key
            .verify(&msg, &signature)
            .map_err(|_| ConsensusError::InvalidSignature(vote.peer_id.clone()))
    }

    fn check_finality(&mut self) {
        if self.finalized {
            return;
        }
        let threshold = consensus_threshold(self.network_size);
        for bucket in self.votes.values() {
            if bucket.len() >= threshold {
                self.finalized = true;
                return;
            }
        }
    }

    /// Return equivocation evidence for `peer_id`, if any.
    pub fn equivocation_evidence(&self, peer_id: &str) -> Option<&Vec<SealVote>> {
        self.equivocation_evidence.get(peer_id)
    }

    /// Number of verified votes for `seal_hash`.
    pub fn vote_count(&self, seal_hash: &str) -> usize {
        self.votes.get(seal_hash).map(|b| b.len()).unwrap_or(0)
    }

    /// Advance to the next view, returning the new proposer from `peers`.
    ///
    /// Clears votes but preserves equivocation evidence.
    pub fn advance_view(&mut self, peers: &[String]) -> String {
        self.view += 1;
        self.votes.clear();
        self.finalized = false;
        self.current_proposer(peers)
    }

    /// Return `sorted_peers[view % len]`.
    pub fn current_proposer(&self, peers: &[String]) -> String {
        if peers.is_empty() {
            return String::new();
        }
        let mut sorted = peers.to_vec();
        sorted.sort();
        sorted[(self.view as usize) % sorted.len()].clone()
    }
}

// ── M27 — State root verification ────────────────────────────────────────────

/// Lightweight quorum-based state root verifier.
///
/// Each peer reports its local state root (a hash of its journal entries). When
/// `threshold` peers agree on the same root, that root is considered canonical.
/// This provides Byzantine-fault-tolerant agreement without full Merkle trees.
pub struct StateRootVerifier {
    /// peer_id -> last known state_root_hex
    peer_roots: BTreeMap<String, String>,
    /// quorum threshold (number of peers that must agree)
    threshold: usize,
}

impl StateRootVerifier {
    pub fn new(threshold: usize) -> Self {
        StateRootVerifier {
            peer_roots: BTreeMap::new(),
            threshold: threshold.max(1),
        }
    }

    /// Record a state root claim from a peer.
    ///
    /// A peer's claim overwrites its previous claim (most-recent wins).
    pub fn record_root(&mut self, peer_id: &str, root_hex: &str) {
        self.peer_roots
            .insert(peer_id.to_string(), root_hex.to_string());
    }

    /// Return the root agreed upon by >= threshold peers, or None.
    ///
    /// When multiple roots meet the threshold, the one with the most votes wins.
    /// Tie-breaking: lexicographically smallest root (deterministic).
    pub fn quorum_root(&self) -> Option<&str> {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for root in self.peer_roots.values() {
            *counts.entry(root.as_str()).or_insert(0) += 1;
        }
        counts
            .into_iter()
            .filter(|(_, count)| *count >= self.threshold)
            .max_by(|(root_a, count_a), (root_b, count_b)| {
                count_a.cmp(count_b).then_with(|| root_b.cmp(root_a))
            })
            .map(|(root, _)| root)
    }

    /// Compute our own state root from a slice of HMAC-chained JSONL lines.
    ///
    /// Uses `DefaultHasher` for a lightweight, non-cryptographic hash — sufficient
    /// for detecting divergence between peers, not for security proofs.
    pub fn compute_local_root(journal_lines: &[&str]) -> String {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let mut h = DefaultHasher::new();
        for line in journal_lines {
            line.hash(&mut h);
        }
        format!("{:016x}", h.finish())
    }

    /// Current number of distinct peers that have reported a root.
    pub fn peer_count(&self) -> usize {
        self.peer_roots.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_consensus_threshold_values() {
        assert_eq!(consensus_threshold(0), 2);
        assert_eq!(consensus_threshold(1), 2);
        assert_eq!(consensus_threshold(2), 2);
        assert_eq!(consensus_threshold(3), 2);
        assert_eq!(consensus_threshold(4), 3);
        assert_eq!(consensus_threshold(6), 4);
        assert_eq!(consensus_threshold(9), 6);
        assert_eq!(consensus_threshold(100), 67);
    }

    #[test]
    fn test_minimum_threshold_is_two() {
        // No single peer should ever determine outcome.
        for n in 0..=3 {
            assert!(
                consensus_threshold(n) >= 2,
                "threshold for n={} must be >=2",
                n
            );
        }
    }

    fn make_vc_vote(sk: &ed25519_dalek::SigningKey, pk_hex: &str, seal_hash: &str) -> SealVote {
        use ed25519_dalek::Signer;
        let mut msg = seal_hash.as_bytes().to_vec();
        msg.extend_from_slice(pk_hex.as_bytes());
        let sig = sk.sign(&msg);
        SealVote::new(pk_hex, seal_hash, hex::encode(sig.to_bytes()))
    }

    #[test]
    fn test_vote_deduplication() {
        let (sk, pk) = make_keypair();
        let vc = VoteCollector::new();
        vc.add_vote(make_vc_vote(&sk, &pk, "hash-1")).unwrap();
        // duplicate from same peer — silently dropped, no error.
        let _ = vc.add_vote(make_vc_vote(&sk, &pk, "hash-1"));
        assert_eq!(vc.vote_count("hash-1"), 1);
    }

    #[test]
    fn test_not_finalized_below_threshold() {
        let (sk1, pk1) = make_keypair();
        let (sk2, pk2) = make_keypair();
        let vc = VoteCollector::new();
        vc.add_vote(make_vc_vote(&sk1, &pk1, "hash-2")).unwrap();
        vc.add_vote(make_vc_vote(&sk2, &pk2, "hash-2")).unwrap();
        // threshold for N=6 is 4
        assert!(!vc.is_finalized("hash-2", 4));
    }

    #[test]
    fn test_finalized_at_threshold() {
        let vc = VoteCollector::new();
        let pairs: Vec<_> = (0..4).map(|_| make_keypair()).collect();
        for (sk, pk) in &pairs {
            vc.add_vote(make_vc_vote(sk, pk, "hash-3")).unwrap();
        }
        assert!(vc.is_finalized("hash-3", 4));
        assert!(vc.finalized_at("hash-3").is_some());
    }

    #[test]
    fn test_seal_proposal_schema() {
        let p = SealProposal::new("abc", 10, "sha", "proposer");
        assert_eq!(p.schema, "urace-consensus-v1");
    }

    // M23 — fork selection tests

    #[test]
    fn fork_selection_longest_chain_wins() {
        let forks = vec![
            ForkCandidate {
                seal_hash: "aaa".into(),
                row_count: 100,
                proposer_peer_id: "p1".into(),
            },
            ForkCandidate {
                seal_hash: "bbb".into(),
                row_count: 200,
                proposer_peer_id: "p2".into(),
            },
            ForkCandidate {
                seal_hash: "ccc".into(),
                row_count: 150,
                proposer_peer_id: "p3".into(),
            },
        ];
        let winner = select_canonical_fork(&forks).unwrap();
        assert_eq!(winner.row_count, 200);
        assert_eq!(winner.seal_hash, "bbb");
    }

    #[test]
    fn fork_selection_tie_broken_by_hash() {
        let forks = vec![
            ForkCandidate {
                seal_hash: "zzz".into(),
                row_count: 50,
                proposer_peer_id: "p1".into(),
            },
            ForkCandidate {
                seal_hash: "aaa".into(),
                row_count: 50,
                proposer_peer_id: "p2".into(),
            },
        ];
        // Tie-breaking: `b.seal_hash.cmp(&a.seal_hash)` in max_by.
        // When a="zzz", b="aaa": "aaa".cmp("zzz") = Less → a wins → "aaa" (second element).
        // When a="aaa", b="zzz": "zzz".cmp("aaa") = Greater → b wins → "zzz".
        // max_by iterates and keeps the last element that is >= previous.
        // For determinism we just assert the result is consistent (always "aaa" wins iteration).
        let winner = select_canonical_fork(&forks).unwrap();
        assert_eq!(winner.seal_hash, "aaa");
    }

    #[test]
    fn fork_selection_empty_returns_none() {
        assert!(select_canonical_fork(&[]).is_none());
    }

    // ── StateRootVerifier tests ───────────────────────────────────────────────

    #[test]
    fn state_root_no_peers_returns_none() {
        let verifier = StateRootVerifier::new(2);
        assert!(verifier.quorum_root().is_none());
    }

    #[test]
    fn state_root_below_threshold_returns_none() {
        let mut verifier = StateRootVerifier::new(2);
        verifier.record_root("peer-a", "aabbccdd00000001");
        assert!(verifier.quorum_root().is_none());
    }

    #[test]
    fn state_root_quorum_reached() {
        let mut verifier = StateRootVerifier::new(2);
        verifier.record_root("peer-a", "aabbccdd00000001");
        verifier.record_root("peer-b", "aabbccdd00000001");
        assert_eq!(verifier.quorum_root(), Some("aabbccdd00000001"));
    }

    #[test]
    fn state_root_disagreement_no_quorum() {
        let mut verifier = StateRootVerifier::new(2);
        verifier.record_root("peer-a", "aaaa");
        verifier.record_root("peer-b", "bbbb");
        assert!(verifier.quorum_root().is_none());
    }

    #[test]
    fn compute_local_root_deterministic() {
        let lines = vec!["line1", "line2", "line3"];
        let r1 = StateRootVerifier::compute_local_root(&lines);
        let r2 = StateRootVerifier::compute_local_root(&lines);
        assert_eq!(r1, r2);
        assert_eq!(r1.len(), 16, "root should be 16-char hex");
    }

    #[test]
    fn compute_local_root_differs_on_different_input() {
        let r1 = StateRootVerifier::compute_local_root(&["line-a"]);
        let r2 = StateRootVerifier::compute_local_root(&["line-b"]);
        assert_ne!(r1, r2);
    }

    #[test]
    fn state_root_peer_overwrites_previous() {
        let mut verifier = StateRootVerifier::new(2);
        verifier.record_root("peer-a", "old-root");
        verifier.record_root("peer-a", "new-root");
        // Only the latest root is stored.
        assert_eq!(verifier.peer_count(), 1);
        verifier.record_root("peer-b", "new-root");
        assert_eq!(verifier.quorum_root(), Some("new-root"));
    }

    // ── 19-C: BFT round tests ─────────────────────────────────────────────────

    fn make_keypair() -> (ed25519_dalek::SigningKey, String) {
        use ed25519_dalek::SigningKey;
        use rand::rngs::OsRng;
        let sk = SigningKey::generate(&mut OsRng);
        let pk_hex = hex::encode(sk.verifying_key().as_bytes());
        (sk, pk_hex)
    }

    fn make_signed_vote(sk: &ed25519_dalek::SigningKey, pk_hex: &str, seal_hash: &str) -> SealVote {
        use ed25519_dalek::Signer;
        let mut msg = seal_hash.as_bytes().to_vec();
        msg.extend_from_slice(pk_hex.as_bytes());
        let sig = sk.sign(&msg);
        SealVote::new(pk_hex, seal_hash, hex::encode(sig.to_bytes()))
    }

    #[test]
    fn bft_unsigned_vote_rejected() {
        let mut round = BftRound::new(3);
        let vote = SealVote::new("not-a-hex-key", "hash-x", "badhex");
        assert!(matches!(
            round.add_vote(vote),
            Err(ConsensusError::InvalidSignature(_))
        ));
    }

    #[test]
    fn bft_equivocation_detected() {
        let (sk, pk_hex) = make_keypair();
        let mut round = BftRound::new(3);
        let v1 = make_signed_vote(&sk, &pk_hex, "hash-A");
        let v2 = make_signed_vote(&sk, &pk_hex, "hash-B");
        round.add_vote(v1).expect("first vote should be accepted");
        let err = round.add_vote(v2).unwrap_err();
        assert!(matches!(err, ConsensusError::Equivocation(_)));
        assert_eq!(round.vote_count("hash-A"), 0);
        assert_eq!(round.vote_count("hash-B"), 0);
    }

    #[test]
    fn bft_finality_requires_supermajority() {
        // network_size=3 → threshold=2
        let mut round = BftRound::new(3);
        let (sk1, pk1) = make_keypair();
        let (sk2, pk2) = make_keypair();
        let v1 = make_signed_vote(&sk1, &pk1, "hash-fin");
        round.add_vote(v1).unwrap();
        assert!(!round.finalized, "one vote is not enough for supermajority");
        let v2 = make_signed_vote(&sk2, &pk2, "hash-fin");
        round.add_vote(v2).unwrap();
        assert!(
            round.finalized,
            "two votes on network of 3 should finalize (threshold=2)"
        );
    }

    /// SEC-3 (CON-01): VoteCollector must verify Ed25519 signatures; unsigned or
    /// invalid-signature votes must be rejected and never counted toward quorum.
    #[test]
    fn test_bft_vote_requires_valid_signature() {
        let (sk, pk_hex) = make_keypair();
        let vc = VoteCollector::new();

        // 1. Valid signed vote: must be accepted.
        let valid = make_vc_vote(&sk, &pk_hex, "hash-signed");
        assert!(
            vc.add_vote(valid).is_ok(),
            "valid signed vote must be accepted"
        );
        assert_eq!(vc.vote_count("hash-signed"), 1);

        // 2. Vote with empty signature_hex: must be rejected.
        let unsigned = SealVote::new(&pk_hex, "hash-unsigned", "");
        assert!(
            matches!(
                vc.add_vote(unsigned),
                Err(ConsensusError::InvalidSignature(_))
            ),
            "empty signature must be rejected"
        );
        assert_eq!(vc.vote_count("hash-unsigned"), 0);

        // 3. Vote with wrong-key signature: must be rejected.
        let (other_sk, _other_pk) = make_keypair();
        // Sign "hash-wrong" with other_sk but claim pk_hex as voter.
        use ed25519_dalek::Signer;
        let mut msg = b"hash-wrong".to_vec();
        msg.extend_from_slice(pk_hex.as_bytes());
        let bad_sig = other_sk.sign(&msg);
        let wrong_key_vote = SealVote::new(&pk_hex, "hash-wrong", hex::encode(bad_sig.to_bytes()));
        assert!(
            matches!(
                vc.add_vote(wrong_key_vote),
                Err(ConsensusError::InvalidSignature(_))
            ),
            "wrong-key signature must be rejected"
        );
        assert_eq!(vc.vote_count("hash-wrong"), 0);
    }

    #[test]
    fn bft_view_change_selects_next_proposer() {
        let peers = vec!["charlie".to_owned(), "alice".to_owned(), "bob".to_owned()];
        // Sorted: ["alice", "bob", "charlie"]
        let mut round = BftRound::new(3);
        assert_eq!(round.view, 0);
        assert_eq!(round.current_proposer(&peers), "alice");
        let p1 = round.advance_view(&peers);
        assert_eq!(round.view, 1);
        assert_eq!(p1, "bob");
    }
}
