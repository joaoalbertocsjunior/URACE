//! Availability proof protocol for feature atom shards.
//!
//! A node proves it holds shards by publishing SHA-384 commitments of each
//! shard's data. The commitment reveals nothing about the shard content but
//! allows a borrower to verify availability before committing equity.

use sha2::{Digest, Sha384};

use crate::fragment::FeatureFragment;

/// A cryptographic commitment to a single shard's content.
/// `commitment` = sha384(shard_data) as lowercase hex.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ShardCommitment {
    pub fragment_id: String,
    pub commitment: String,
}

/// Compute a commitment for a single shard. Does not expose `shard_data`.
pub fn compute_shard_commitment(frag: &FeatureFragment) -> ShardCommitment {
    let hash = Sha384::digest(&frag.shard_data);
    ShardCommitment {
        fragment_id: frag.fragment_id.clone(),
        commitment: hex::encode(hash),
    }
}

/// Produce one commitment per shard. The resulting slice can be shared with
/// a potential borrower without revealing any shard content.
pub fn prove_availability(frags: &[FeatureFragment]) -> Vec<ShardCommitment> {
    frags.iter().map(compute_shard_commitment).collect()
}

/// Check that all atoms in a DAG have enough shards available in `store`
/// to reconstruct them (i.e., at least `threshold` of `total_shards`).
///
/// Returns the atom IDs for which shard availability is insufficient.
pub fn verify_dag_shard_availability(
    dag: &crate::dependency_dag::DagResolution,
    store: &crate::fragment_store::FragmentStore,
    total_shards: usize,
    threshold: usize,
) -> Vec<String> {
    let total_u8 = total_shards.min(u8::MAX as usize) as u8;
    dag.all_atom_ids()
        .into_iter()
        .filter(|atom_id| {
            let available = store.retrieve_shards_for_atom(atom_id, total_u8).len();
            available < threshold
        })
        .collect()
}

/// Verify that a set of commitments covers all `expected_fragment_ids` and
/// that every commitment string is non-empty (ruling out placeholder values).
///
/// Returns `true` only when every expected ID has a non-empty commitment.
/// Fabricated commitments (wrong hash value) pass this check — the full
/// integrity proof requires the buyer to re-derive the hash after receiving
/// shards; this function checks *presence*, not *correctness* of the hash.
pub fn verify_availability(
    commitments: &[ShardCommitment],
    expected_fragment_ids: &[String],
) -> bool {
    expected_fragment_ids.iter().all(|id| {
        commitments
            .iter()
            .any(|c| &c.fragment_id == id && !c.commitment.is_empty())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fragment::fragment_atom;

    #[test]
    fn availability_proof_round_trip() {
        let frags = fragment_atom("atom-avail-1", b"shard-content-data", 3, 2);
        let expected_ids: Vec<String> = frags.iter().map(|f| f.fragment_id.clone()).collect();

        let commitments = prove_availability(&frags);
        assert_eq!(commitments.len(), 3);
        assert!(verify_availability(&commitments, &expected_ids));
    }

    #[test]
    fn availability_proof_missing_shard_fails() {
        let frags = fragment_atom("atom-avail-2", b"payload", 3, 2);
        let expected_ids: Vec<String> = frags.iter().map(|f| f.fragment_id.clone()).collect();

        // Only prove 2 of 3 shards.
        let commitments = prove_availability(&frags[..2]);
        assert!(
            !verify_availability(&commitments, &expected_ids),
            "missing shard must cause verify to return false"
        );
    }

    #[test]
    fn availability_proof_fabricated_id_fails() {
        let frags = fragment_atom("atom-avail-3", b"payload", 3, 2);

        // Commitment with a fragment_id that was never produced.
        let fake = vec![ShardCommitment {
            fragment_id: "fabricated-id-not-in-atom".to_string(),
            commitment: hex::encode(Sha384::digest(b"anything")),
        }];
        let expected_ids: Vec<String> = frags.iter().map(|f| f.fragment_id.clone()).collect();
        assert!(!verify_availability(&fake, &expected_ids));
    }

    #[test]
    fn availability_proof_empty_commitment_fails() {
        let frags = fragment_atom("atom-avail-4", b"payload", 3, 2);
        let expected_ids: Vec<String> = frags.iter().map(|f| f.fragment_id.clone()).collect();

        // Commitment with correct ID but empty hash string.
        let hollow: Vec<ShardCommitment> = frags
            .iter()
            .map(|f| ShardCommitment {
                fragment_id: f.fragment_id.clone(),
                commitment: String::new(),
            })
            .collect();
        assert!(!verify_availability(&hollow, &expected_ids));
    }
}
