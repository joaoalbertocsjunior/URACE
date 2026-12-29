//! Feature set composition — groups of atoms with a declared purpose.
//!
//! A `FeatureSet` is a named collection of atoms that together fulfil a
//! composite capability. Sets enable fine-grained equity ownership without
//! requiring callers to manage N independent borrow flows; `borrow_set()`
//! (Sprint 171) atomically acquires all atoms and distributes payment
//! proportionally across their respective owners.

use sha2::{Digest, Sha384};
use thiserror::Error;
use time::OffsetDateTime;

/// A validated, immutable grouping of feature atoms sharing a declared purpose.
///
/// `id` is derived deterministically from the sorted atom IDs and the purpose
/// string, so the same logical set always produces the same ID regardless of
/// declaration order.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FeatureSet {
    /// sha384(sorted_atom_ids_joined_by_"|" + ":" + purpose) as hex.
    pub id: String,
    /// Atom IDs in declaration order (deduplicated before storage).
    pub atom_ids: Vec<String>,
    pub declared_purpose: String,
    /// Unix timestamp (seconds) of set creation.
    pub created_at: u64,
}

#[derive(Debug, Error)]
pub enum SetCompositionError {
    #[error("cannot compose an empty set")]
    EmptySet,
    #[error("duplicate atom ID in composition request: {0}")]
    DuplicateAtom(String),
    #[error("atom not found in catalog: {0}")]
    AtomNotFound(String),
    #[error("atom {0} is not active (lifecycle is deprecated or obsolete)")]
    AtomNotActive(String),
    #[error("atom {0} has not passed quality proof")]
    AtomNotQualityProven(String),
}

/// Compute the set ID from a sorted, deduplicated list of atom IDs and a purpose.
pub(crate) fn set_id(sorted_atom_ids: &[String], purpose: &str) -> String {
    let mut h = Sha384::new();
    h.update(sorted_atom_ids.join("|").as_bytes());
    h.update(b":");
    h.update(purpose.as_bytes());
    hex::encode(h.finalize())
}

/// Build a `FeatureSet` from already-validated inputs. Used by `FeatureCatalog::compose_features`
/// and the CLI `urace features compose`.
pub fn build_set(atom_ids: Vec<String>, purpose: &str) -> FeatureSet {
    let mut sorted = atom_ids.clone();
    sorted.sort();
    let id = set_id(&sorted, purpose);
    let created_at = OffsetDateTime::now_utc().unix_timestamp() as u64;
    FeatureSet {
        id,
        atom_ids,
        declared_purpose: purpose.to_string(),
        created_at,
    }
}
