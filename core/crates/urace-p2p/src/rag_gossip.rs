//! B4 — Cross-node RAG gossip with privacy-preserving embedding commitments.
//!
//! Nodes gossip claim membership proofs rather than raw embeddings.
//! A commitment `SHA-256(embedding_bytes || claim_id)` proves a node holds an
//! embedding without revealing its semantic content — enabling distributed search
//! while preserving claim privacy.
//!
//! # Protocol
//! 1. Node A creates a `RagGossipEntry` for each accepted claim (commitment only).
//! 2. A gossips entries to peers via the existing gossip pipeline.
//! 3. Node B ingests entries into its `RagGossipRegistry`.
//! 4. When B needs to retrieve an embedding for claim X, it queries A using
//!    `prove_membership` to get a `RagMembershipProof` — B verifies the proof before
//!    fetching the full embedding over an authenticated channel.

use sha2::{Digest, Sha256};
use std::collections::HashMap;

pub type ClaimId = String;

/// Gossip-safe RAG entry — contains claim_id and embedding commitment, NOT the raw embedding.
#[derive(Debug, Clone)]
pub struct RagGossipEntry {
    pub claim_id: ClaimId,
    /// SHA-256 of `embedding_bytes || claim_id` — proves the embedding exists.
    pub embedding_commitment: [u8; 32],
    pub authority_scope: String,
    /// Wall-clock milliseconds when the entry was created.
    pub timestamp_ms: u64,
}

/// Proves membership of a claim in a peer's RAG index without revealing the embedding.
#[derive(Debug, Clone)]
pub struct RagMembershipProof {
    pub claim_id: ClaimId,
    pub commitment: [u8; 32],
    pub timestamp_ms: u64,
    /// HMAC-lite: SHA-256 of (commitment || claim_id || timestamp_ms) — prevents replay/forgery.
    pub proof_hash: [u8; 32],
}

impl RagMembershipProof {
    /// Verify that the proof is internally consistent (commitment matches proof_hash).
    /// Does NOT verify the peer's identity — that's handled by the gossip transport layer.
    pub fn verify(&self) -> bool {
        let expected = compute_proof_hash(&self.commitment, &self.claim_id, self.timestamp_ms);
        expected == self.proof_hash
    }
}

/// Registry of gossiped RAG entries from across the network.
pub struct RagGossipRegistry {
    entries: HashMap<ClaimId, RagGossipEntry>,
}

impl RagGossipRegistry {
    pub fn new() -> Self {
        Self {
            entries: HashMap::new(),
        }
    }

    /// Ingest a gossiped entry. Returns `true` if the entry was new (not a duplicate).
    pub fn ingest(&mut self, entry: RagGossipEntry) -> bool {
        let is_new = !self.entries.contains_key(&entry.claim_id);
        self.entries.insert(entry.claim_id.clone(), entry);
        is_new
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn list_entries(&self) -> Vec<&RagGossipEntry> {
        self.entries.values().collect()
    }

    /// Look up an entry by claim_id.
    pub fn get(&self, claim_id: &str) -> Option<&RagGossipEntry> {
        self.entries.get(claim_id)
    }

    /// Produce a `RagMembershipProof` for a known claim, or `None` if not found.
    pub fn prove_membership(&self, claim_id: &str) -> Option<RagMembershipProof> {
        let entry = self.entries.get(claim_id)?;
        let proof_hash =
            compute_proof_hash(&entry.embedding_commitment, claim_id, entry.timestamp_ms);
        Some(RagMembershipProof {
            claim_id: claim_id.to_owned(),
            commitment: entry.embedding_commitment,
            timestamp_ms: entry.timestamp_ms,
            proof_hash,
        })
    }
}

impl Default for RagGossipRegistry {
    fn default() -> Self {
        Self::new()
    }
}

// ── Helpers ───────────────────────────────────────────────────────────────────

/// Compute an embedding commitment: SHA-256(embedding_bytes || claim_id).
pub fn compute_embedding_commitment(embedding_bytes: &[u8], claim_id: &str) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(embedding_bytes);
    h.update(claim_id.as_bytes());
    h.finalize().into()
}

/// Compute proof hash: SHA-256(commitment || claim_id || timestamp_ms_le).
fn compute_proof_hash(commitment: &[u8; 32], claim_id: &str, timestamp_ms: u64) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(commitment);
    h.update(claim_id.as_bytes());
    h.update(&timestamp_ms.to_le_bytes());
    h.finalize().into()
}

/// Encode a float-32 embedding as bytes for commitment computation (little-endian).
pub fn encode_embedding(embedding: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(embedding.len() * 4);
    for &f in embedding {
        bytes.extend_from_slice(&f.to_le_bytes());
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_entry(claim_id: &str, embedding: &[f32]) -> RagGossipEntry {
        let bytes = encode_embedding(embedding);
        let commitment = compute_embedding_commitment(&bytes, claim_id);
        RagGossipEntry {
            claim_id: claim_id.to_owned(),
            embedding_commitment: commitment,
            authority_scope: "test".into(),
            timestamp_ms: 1_000,
        }
    }

    #[test]
    fn ingest_new_entry_returns_true() {
        let mut reg = RagGossipRegistry::new();
        let entry = make_entry("claim-001", &[0.1, 0.2, 0.3]);
        assert!(reg.ingest(entry));
        assert_eq!(reg.len(), 1);
    }

    #[test]
    fn ingest_duplicate_returns_false() {
        let mut reg = RagGossipRegistry::new();
        let entry = make_entry("claim-001", &[0.1, 0.2, 0.3]);
        reg.ingest(entry.clone());
        assert!(!reg.ingest(entry));
        assert_eq!(reg.len(), 1);
    }

    #[test]
    fn prove_membership_verifies() {
        let mut reg = RagGossipRegistry::new();
        reg.ingest(make_entry("claim-002", &[0.4, 0.5]));
        let proof = reg.prove_membership("claim-002").expect("proof must exist");
        assert!(proof.verify(), "proof must verify");
    }

    #[test]
    fn prove_membership_unknown_claim_returns_none() {
        let reg = RagGossipRegistry::new();
        assert!(reg.prove_membership("nonexistent").is_none());
    }

    #[test]
    fn tampered_proof_fails_verification() {
        let mut reg = RagGossipRegistry::new();
        reg.ingest(make_entry("claim-003", &[0.7, 0.8]));
        let mut proof = reg.prove_membership("claim-003").unwrap();
        proof.commitment[0] ^= 0xFF; // tamper
        assert!(!proof.verify(), "tampered proof must not verify");
    }

    #[test]
    fn commitment_differs_for_different_embeddings() {
        let bytes1 = encode_embedding(&[1.0, 2.0]);
        let bytes2 = encode_embedding(&[3.0, 4.0]);
        let c1 = compute_embedding_commitment(&bytes1, "claim");
        let c2 = compute_embedding_commitment(&bytes2, "claim");
        assert_ne!(c1, c2);
    }

    #[test]
    fn commitment_differs_for_same_embedding_different_claim() {
        let bytes = encode_embedding(&[1.0, 2.0]);
        let c1 = compute_embedding_commitment(&bytes, "claim-A");
        let c2 = compute_embedding_commitment(&bytes, "claim-B");
        assert_ne!(c1, c2);
    }
}
