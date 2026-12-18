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
            let right = if chunk.len() == 2 { &chunk[1] } else { &chunk[0] };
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
}
