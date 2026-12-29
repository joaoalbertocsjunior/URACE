//! Merkle audit tree over batches of ledger entry digests.

use sha2::Digest;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct MerkleRoot {
    pub root_hash: String,
    pub entry_count: usize,
    pub computed_at_ms: u64,
}

/// Compute a Merkle root from a list of leaf digests (SHA-256 hex strings).
/// Uses SHA-256 pairwise hashing; odd-count levels duplicate the last leaf.
pub fn compute_merkle_root(leaf_digests: &[String]) -> Option<MerkleRoot> {
    if leaf_digests.is_empty() {
        return None;
    }
    let mut level: Vec<Vec<u8>> = leaf_digests
        .iter()
        .map(|d| hex::decode(d).unwrap_or_default())
        .collect();
    while level.len() > 1 {
        let mut next = Vec::new();
        for chunk in level.chunks(2) {
            let left = &chunk[0];
            let right = if chunk.len() == 2 {
                &chunk[1]
            } else {
                &chunk[0]
            };
            let mut h = sha2::Sha256::new();
            h.update(left);
            h.update(right);
            next.push(h.finalize().to_vec());
        }
        level = next;
    }
    let root_hash = hex::encode(&level[0]);
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    Some(MerkleRoot {
        root_hash,
        entry_count: leaf_digests.len(),
        computed_at_ms: now_ms,
    })
}

/// Verify that the given leaf set produces the same root hash.
pub fn verify_inclusion(leaf_digests: &[String], root: &MerkleRoot) -> bool {
    compute_merkle_root(leaf_digests)
        .map(|r| r.root_hash == root.root_hash)
        .unwrap_or(false)
}

// ---------------------------------------------------------------------------
// CHAIN-2 Wave 11: MerkleAuditTree with proof generation/verification
// ---------------------------------------------------------------------------

/// A stateful Merkle audit tree that accumulates (entry_id, payload_digest) pairs.
#[derive(Debug, Clone, Default)]
pub struct MerkleAuditTree {
    entries: Vec<(String, [u8; 32])>,
}

impl MerkleAuditTree {
    pub fn new() -> Self {
        Self::default()
    }

    /// Append a new (entry_id, payload_digest) leaf.
    pub fn add_entry(&mut self, entry_id: &str, payload_digest: &[u8; 32]) {
        self.entries.push((entry_id.to_owned(), *payload_digest));
    }

    /// Compute the SHA-256 Merkle root over all current leaves.
    /// Returns `None` if the tree is empty.
    pub fn root(&self) -> Option<[u8; 32]> {
        if self.entries.is_empty() {
            return None;
        }
        let leaves: Vec<[u8; 32]> = self.entries.iter().map(|(_, d)| *d).collect();
        Some(merkle_root_from_leaves(&leaves))
    }

    /// Independent verification: recompute the Merkle root from a slice of
    /// (entry_id, payload_digest) pairs and compare against `expected_root`.
    pub fn verify_root(entries: &[(String, [u8; 32])], expected_root: &[u8; 32]) -> bool {
        if entries.is_empty() {
            return false;
        }
        let leaves: Vec<[u8; 32]> = entries.iter().map(|(_, d)| *d).collect();
        merkle_root_from_leaves(&leaves) == *expected_root
    }

    /// Generate a Merkle inclusion proof for the named entry.
    pub fn generate_proof(&self, entry_id: &str) -> Option<MerkleProof> {
        let leaf_index = self.entries.iter().position(|(id, _)| id == entry_id)?;
        let leaves: Vec<[u8; 32]> = self.entries.iter().map(|(_, d)| *d).collect();
        let siblings = compute_proof_siblings(&leaves, leaf_index);
        let root = merkle_root_from_leaves(&leaves);
        Some(MerkleProof {
            leaf_index,
            siblings,
            root,
        })
    }
}

/// A sibling-path Merkle proof for a single leaf.
#[derive(Debug, Clone)]
pub struct MerkleProof {
    pub leaf_index: usize,
    pub siblings: Vec<[u8; 32]>,
    pub root: [u8; 32],
}

/// Verify a `MerkleProof` against an `entry_id` and its `payload_digest`.
pub fn verify_proof(proof: &MerkleProof, _entry_id: &str, payload_digest: &[u8; 32]) -> bool {
    let mut current = *payload_digest;
    let mut index = proof.leaf_index;
    for sibling in &proof.siblings {
        let mut h = sha2::Sha256::new();
        if index % 2 == 0 {
            h.update(current);
            h.update(sibling);
        } else {
            h.update(sibling);
            h.update(current);
        }
        current = h.finalize().into();
        index /= 2;
    }
    current == proof.root
}

// --- internal helpers -------------------------------------------------------

fn merkle_root_from_leaves(leaves: &[[u8; 32]]) -> [u8; 32] {
    if leaves.len() == 1 {
        return leaves[0];
    }
    let mut level: Vec<[u8; 32]> = leaves.to_vec();
    while level.len() > 1 {
        let mut next = Vec::new();
        for chunk in level.chunks(2) {
            let left = chunk[0];
            let right = if chunk.len() == 2 { chunk[1] } else { chunk[0] };
            let mut h = sha2::Sha256::new();
            h.update(left);
            h.update(right);
            next.push(h.finalize().into());
        }
        level = next;
    }
    level[0]
}

fn compute_proof_siblings(leaves: &[[u8; 32]], leaf_index: usize) -> Vec<[u8; 32]> {
    let mut siblings = Vec::new();
    let mut level: Vec<[u8; 32]> = leaves.to_vec();
    let mut index = leaf_index;
    while level.len() > 1 {
        let sibling_index = if index % 2 == 0 {
            (index + 1).min(level.len() - 1)
        } else {
            index - 1
        };
        siblings.push(level[sibling_index]);
        let mut next = Vec::new();
        for chunk in level.chunks(2) {
            let left = chunk[0];
            let right = if chunk.len() == 2 { chunk[1] } else { chunk[0] };
            let mut h = sha2::Sha256::new();
            h.update(left);
            h.update(right);
            next.push(h.finalize().into());
        }
        level = next;
        index /= 2;
    }
    siblings
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sha256_hex(data: &[u8]) -> String {
        hex::encode(sha2::Sha256::digest(data))
    }

    fn leaf(s: &str) -> String {
        sha256_hex(s.as_bytes())
    }

    #[test]
    fn test_merkle_single_leaf() {
        let digest = leaf("only-leaf");
        let root = compute_merkle_root(&[digest.clone()]).unwrap();
        // Single leaf: while loop never fires (level.len() == 1), so root_hash == leaf digest.
        assert_eq!(root.root_hash, digest);
        assert_eq!(root.entry_count, 1);
    }

    #[test]
    fn test_merkle_deterministic() {
        let leaves: Vec<String> = vec!["a", "b", "c"].iter().map(|s| leaf(s)).collect();
        let r1 = compute_merkle_root(&leaves).unwrap();
        let r2 = compute_merkle_root(&leaves).unwrap();
        assert_eq!(r1.root_hash, r2.root_hash);
    }

    #[test]
    fn test_merkle_tampered_leaf_different_root() {
        let leaves: Vec<String> = vec!["a", "b", "c"].iter().map(|s| leaf(s)).collect();
        let r1 = compute_merkle_root(&leaves).unwrap();
        let mut tampered = leaves.clone();
        tampered[1] = leaf("TAMPERED");
        let r2 = compute_merkle_root(&tampered).unwrap();
        assert_ne!(r1.root_hash, r2.root_hash);
    }

    #[test]
    fn test_merkle_inclusion_verify() {
        let leaves: Vec<String> = vec!["x", "y", "z"].iter().map(|s| leaf(s)).collect();
        let root = compute_merkle_root(&leaves).unwrap();
        assert!(verify_inclusion(&leaves, &root));
        let mut bad = leaves.clone();
        bad[0] = leaf("wrong");
        assert!(!verify_inclusion(&bad, &root));
    }

    // -----------------------------------------------------------------------
    // CHAIN-2 Wave 11: MerkleAuditTree + MerkleProof
    // -----------------------------------------------------------------------

    fn digest_arr(s: &str) -> [u8; 32] {
        sha2::Sha256::digest(s.as_bytes()).into()
    }

    fn build_tree_4() -> MerkleAuditTree {
        let mut tree = MerkleAuditTree::new();
        for label in &["alpha", "beta", "gamma", "delta"] {
            tree.add_entry(label, &digest_arr(label));
        }
        tree
    }

    #[test]
    fn test_audit_tree_root_four_entries() {
        let tree = build_tree_4();
        assert!(tree.root().is_some());
        // root is deterministic
        let tree2 = build_tree_4();
        assert_eq!(tree.root(), tree2.root());
    }

    #[test]
    fn test_audit_tree_root_changes_on_tamper() {
        let tree_a = build_tree_4();
        let mut tree_b = MerkleAuditTree::new();
        tree_b.add_entry("alpha", &digest_arr("alpha"));
        tree_b.add_entry("beta", &digest_arr("TAMPERED")); // different
        tree_b.add_entry("gamma", &digest_arr("gamma"));
        tree_b.add_entry("delta", &digest_arr("delta"));
        assert_ne!(tree_a.root(), tree_b.root());
    }

    #[test]
    fn test_verify_root_independent() {
        let tree = build_tree_4();
        let root = tree.root().unwrap();
        let entries: Vec<(String, [u8; 32])> = ["alpha", "beta", "gamma", "delta"]
            .iter()
            .map(|s| (s.to_string(), digest_arr(s)))
            .collect();
        assert!(MerkleAuditTree::verify_root(&entries, &root));
        // tamper one entry
        let mut bad = entries.clone();
        bad[2] = ("gamma".to_string(), digest_arr("DIFFERENT"));
        assert!(!MerkleAuditTree::verify_root(&bad, &root));
    }

    #[test]
    fn test_proof_generation_and_verification() {
        let tree = build_tree_4();
        for label in &["alpha", "beta", "gamma", "delta"] {
            let proof = tree.generate_proof(label).expect("proof exists");
            assert!(verify_proof(&proof, label, &digest_arr(label)));
        }
    }

    #[test]
    fn test_proof_fails_wrong_digest() {
        let tree = build_tree_4();
        let proof = tree.generate_proof("alpha").unwrap();
        // wrong digest → proof must fail
        assert!(!verify_proof(&proof, "alpha", &digest_arr("WRONG")));
    }

    #[test]
    fn test_proof_missing_entry_returns_none() {
        let tree = build_tree_4();
        assert!(tree.generate_proof("nonexistent").is_none());
    }
}
