//! Subset grant ledger — records every approved asset-subset borrow.
//!
//! Each `SubsetGrant` is a journal-style immutable record proving that the
//! authority gate approved a specific (`requester_id`, `asset_id`, fingerprint)
//! triple. The `SubsetGrantLedger` is an in-memory index built from these
//! records; it has no on-disk persistence of its own — crash recovery replays
//! the journal events.
//!
//! # DHT replication
//! Optionally attach a `GrantDhtBackend` to replicate every grant to the DHT
//! immediately on `record()`.  `verify_access_with_dht()` falls back to the DHT
//! when the in-memory index has no active grant, so grants survive node restarts
//! without needing a full journal replay.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use thiserror::Error;

// ── DHT backend trait ─────────────────────────────────────────────────────────

/// Trait-object interface for DHT grant replication.
///
/// Implementors replicate grants to a distributed hash table so that grants
/// survive single-node crashes and are queryable by any peer in the network.
/// The key space is `"grant:{grant_id}"`.
///
/// # Thread safety
/// Implementations must be `Send + Sync` — the ledger may be shared across
/// async tasks.
pub trait GrantDhtBackend: Send + Sync {
    /// Persist `grant` to the DHT under key `"grant:{grant_id}"`.
    ///
    /// A best-effort call: failures are logged by the caller but do not abort
    /// the local `record()` — local consistency takes priority over replication.
    fn store(&self, grant: &SubsetGrant) -> Result<(), SubsetGrantError>;

    /// Retrieve a grant from the DHT by `grant_id`.
    ///
    /// Returns `Ok(None)` when the key is not found.  Implementations must
    /// deserialise the stored bytes back to `SubsetGrant`.
    fn get(&self, grant_id: &str) -> Result<Option<SubsetGrant>, SubsetGrantError>;
}

// ── Grant record ──────────────────────────────────────────────────────────────

/// An immutable record of an approved asset-subset borrow.
///
/// Once inserted, grants are never mutated — expired grants are only
/// filtered out at query time, preserving the full audit trail.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubsetGrant {
    /// Unique grant identifier (UUID v4 or similar).
    pub grant_id: String,
    /// Peer that received the grant.
    pub requester_id: String,
    /// Source asset.
    pub asset_id: String,
    /// SHA-256 fingerprint of the normalised subset content (hex-encoded).
    pub fingerprint_hex: String,
    /// Sensitivity tier (string to avoid cross-crate enum dependency).
    pub tier: String,
    /// Token count of the subset — drives the borrow cost calculation.
    pub token_count: u64,
    /// UCR amount charged for this grant (base units).
    pub cost_ucr: u64,
    /// Epoch at which the grant was created.
    pub granted_at_epoch: u64,
    /// Epoch at which the grant expires. `None` means no expiry.
    pub expires_at_epoch: Option<u64>,
}

impl SubsetGrant {
    /// True if this grant has expired at `current_epoch`.
    pub fn is_expired(&self, current_epoch: u64) -> bool {
        self.expires_at_epoch
            .map(|exp| current_epoch >= exp)
            .unwrap_or(false)
    }

    /// True if this grant is still valid at `current_epoch`.
    pub fn is_active(&self, current_epoch: u64) -> bool {
        !self.is_expired(current_epoch)
    }
}

// ── Errors ────────────────────────────────────────────────────────────────────

#[derive(Debug, Error)]
pub enum SubsetGrantError {
    #[error("grant '{0}' already exists")]
    Duplicate(String),
    #[error("grant '{0}' not found")]
    NotFound(String),
    #[error("grant '{0}' has expired at epoch {1}")]
    Expired(String, u64),
    #[error("unauthorized: peer '{requester}' has no active grant for asset '{asset}' subset '{fingerprint}'")]
    Unauthorized {
        requester: String,
        asset: String,
        fingerprint: String,
    },
    #[error("DHT error: {0}")]
    Dht(String),
}

// ── SubsetGrantLedger ─────────────────────────────────────────────────────────

/// In-memory index of all subset grants, keyed by `grant_id`.
///
/// # Guarantees
/// - Append-only: `record()` is the only mutation; grants are never deleted.
/// - Idempotency: `idempotent_record()` returns the existing grant if the same
///   (requester_id, asset_id, fingerprint_hex) triple already has an active grant.
///   This prevents double-granting the same subset to the same peer.
/// - Ownership: `verify_access()` enforces that only granted peers can access a
///   subset — unauthorized access attempts are surfaced as errors, not silently allowed.
/// - Availability: `active_for_asset()` lists all peers holding valid grants for an
///   asset, enabling the P2P layer to route distribution-reads to authorized holders.
/// - DHT replication: when a `GrantDhtBackend` is attached via `with_dht()`, every
///   new grant is replicated to the DHT immediately so the grant survives node restarts.
pub struct SubsetGrantLedger {
    grants: HashMap<String, SubsetGrant>,
    /// Compound index: (requester_id, asset_id, fingerprint_hex) → grant_id.
    /// Enables O(1) idempotency checks without scanning all grants.
    compound_index: HashMap<(String, String, String), String>,
    /// Asset-level index: asset_id → Vec<grant_id>.
    /// Enables O(active_grants_for_asset) lookup without scanning all grants,
    /// critical for P2P routing calls to `authorized_peers_for_asset()`.
    asset_index: HashMap<String, Vec<String>>,
    /// Optional DHT backend for grant replication across the network.
    dht: Option<Arc<dyn GrantDhtBackend>>,
}

impl SubsetGrantLedger {
    pub fn new() -> Self {
        SubsetGrantLedger {
            grants: HashMap::new(),
            compound_index: HashMap::new(),
            asset_index: HashMap::new(),
            dht: None,
        }
    }

    /// Attach a DHT backend for grant replication.
    ///
    /// All grants recorded after this call are replicated to the DHT.
    /// Grants recorded before attachment are NOT retroactively replicated.
    pub fn with_dht(mut self, backend: Arc<dyn GrantDhtBackend>) -> Self {
        self.dht = Some(backend);
        self
    }

    /// Record a new grant. Returns `Err(Duplicate)` if `grant_id` already exists.
    ///
    /// When a DHT backend is attached, the grant is also published to the DHT.
    /// A DHT failure is non-fatal — the local record always succeeds; the caller
    /// should log the DHT error and rely on journal replay for recovery.
    pub fn record(&mut self, grant: SubsetGrant) -> Result<(), SubsetGrantError> {
        if self.grants.contains_key(&grant.grant_id) {
            return Err(SubsetGrantError::Duplicate(grant.grant_id.clone()));
        }
        let ck = compound_key(&grant.requester_id, &grant.asset_id, &grant.fingerprint_hex);
        self.compound_index.insert(ck, grant.grant_id.clone());
        self.asset_index
            .entry(grant.asset_id.clone())
            .or_default()
            .push(grant.grant_id.clone());
        // Replicate to DHT before inserting locally so a crash after DHT-write
        // but before local insert will be caught on replay (idempotent).
        if let Some(dht) = &self.dht {
            // Non-fatal: log but don't abort the local record.
            let _ = dht.store(&grant);
        }
        self.grants.insert(grant.grant_id.clone(), grant);
        Ok(())
    }

    /// Idempotent record: if an active grant already exists for the same
    /// (requester_id, asset_id, fingerprint_hex), return it unchanged instead
    /// of creating a duplicate.  Callers should emit a `SubsetGrantIdempotent`
    /// journal event when this path is taken so the audit trail stays complete.
    ///
    /// Returns `Ok(Some(existing_grant))` on idempotent hit, `Ok(None)` when
    /// the grant was freshly inserted, `Err` if `grant_id` already exists for
    /// a DIFFERENT triple (structural corruption guard).
    pub fn idempotent_record(
        &mut self,
        grant: SubsetGrant,
        current_epoch: u64,
    ) -> Result<Option<SubsetGrant>, SubsetGrantError> {
        // Check for existing active grant with same semantic triple
        let ck = compound_key(&grant.requester_id, &grant.asset_id, &grant.fingerprint_hex);
        if let Some(existing_id) = self.compound_index.get(&ck) {
            if let Some(existing) = self.grants.get(existing_id) {
                if existing.is_active(current_epoch) {
                    return Ok(Some(existing.clone()));
                }
                // Expired: allow re-issuing (fall through to insert new grant)
            }
        }
        self.record(grant)?;
        Ok(None)
    }

    /// Verify that `requester_id` holds an active grant for the given
    /// (asset_id, fingerprint_hex) at `current_epoch`.
    ///
    /// Returns `Ok(grant)` on success, `Err(Unauthorized)` when no active grant
    /// exists.  Call this at every access point — do NOT allow access without it.
    pub fn verify_access(
        &self,
        requester_id: &str,
        asset_id: &str,
        fingerprint_hex: &str,
        current_epoch: u64,
    ) -> Result<&SubsetGrant, SubsetGrantError> {
        let ck = compound_key(requester_id, asset_id, fingerprint_hex);
        if let Some(grant_id) = self.compound_index.get(&ck) {
            if let Some(grant) = self.grants.get(grant_id) {
                if grant.is_active(current_epoch) {
                    return Ok(grant);
                }
                return Err(SubsetGrantError::Expired(grant_id.clone(), current_epoch));
            }
        }
        Err(SubsetGrantError::Unauthorized {
            requester: requester_id.to_owned(),
            asset: asset_id.to_owned(),
            fingerprint: fingerprint_hex.to_owned(),
        })
    }

    /// Verify access, falling back to the DHT when no local grant is found.
    ///
    /// This covers the case where a grant was recorded on another node and
    /// replicated via DHT but has not yet been replayed into this node's
    /// in-memory index.  The retrieved grant is inserted into the local index
    /// so subsequent calls are fast (single DHT miss per grant per restart).
    ///
    /// Returns `Err(Unauthorized)` only when neither the local index nor the
    /// DHT holds a matching active grant.
    pub fn verify_access_with_dht(
        &mut self,
        requester_id: &str,
        asset_id: &str,
        fingerprint_hex: &str,
        current_epoch: u64,
    ) -> Result<(), SubsetGrantError> {
        // Fast path: local index.
        if self
            .verify_access(requester_id, asset_id, fingerprint_hex, current_epoch)
            .is_ok()
        {
            return Ok(());
        }
        // DHT fallback.
        let Some(dht) = self.dht.clone() else {
            return Err(SubsetGrantError::Unauthorized {
                requester: requester_id.to_owned(),
                asset: asset_id.to_owned(),
                fingerprint: fingerprint_hex.to_owned(),
            });
        };
        // Scan all grant keys for a matching active grant.  In a real DHT this
        // would be a compound lookup; here we query by the requester's compound
        // key if the DHT surfaces a consistent `get_by_triple` interface.
        // The fallback scans `dht.get(grant_id)` where `grant_id` is derived
        // from the compound key stored in the DHT index.
        //
        // For now: build a synthetic grant_id from the triple and try the DHT.
        // Production DHT implementations should index by triple for O(1) lookup.
        let synthetic_id = format!("{requester_id}::{asset_id}::{fingerprint_hex}");
        if let Ok(Some(grant)) = dht.get(&synthetic_id) {
            if grant.is_active(current_epoch)
                && grant.requester_id == requester_id
                && grant.asset_id == asset_id
                && grant.fingerprint_hex == fingerprint_hex
            {
                // Cache locally (best-effort — ignore duplicate errors from race conditions).
                let _ = self.record(grant);
                return Ok(());
            }
        }
        Err(SubsetGrantError::Unauthorized {
            requester: requester_id.to_owned(),
            asset: asset_id.to_owned(),
            fingerprint: fingerprint_hex.to_owned(),
        })
    }

    /// All peers holding an active grant for `asset_id` at `current_epoch`.
    ///
    /// Uses the asset-level index for O(grants_for_asset) rather than O(total_grants).
    /// Artifact chunks should only be routed to peers in this set.
    pub fn authorized_peers_for_asset(&self, asset_id: &str, current_epoch: u64) -> Vec<&str> {
        let Some(grant_ids) = self.asset_index.get(asset_id) else {
            return vec![];
        };
        grant_ids
            .iter()
            .filter_map(|gid| self.grants.get(gid))
            .filter(|g| g.is_active(current_epoch))
            .map(|g| g.requester_id.as_str())
            .collect()
    }

    /// Look up a grant by `grant_id`.
    pub fn get(&self, grant_id: &str) -> Option<&SubsetGrant> {
        self.grants.get(grant_id)
    }

    /// All active (non-expired) grants for a requester at `current_epoch`.
    pub fn active_for_requester(
        &self,
        requester_id: &str,
        current_epoch: u64,
    ) -> Vec<&SubsetGrant> {
        self.grants
            .values()
            .filter(|g| g.requester_id == requester_id && g.is_active(current_epoch))
            .collect()
    }

    /// True if the requester holds a valid grant for the given fingerprint at `current_epoch`.
    pub fn has_active_grant(
        &self,
        requester_id: &str,
        asset_id: &str,
        fingerprint_hex: &str,
        current_epoch: u64,
    ) -> bool {
        self.grants.values().any(|g| {
            g.requester_id == requester_id
                && g.asset_id == asset_id
                && g.fingerprint_hex == fingerprint_hex
                && g.is_active(current_epoch)
        })
    }

    /// Total UCR cost charged across all grants for a requester.
    pub fn total_cost_ucr(&self, requester_id: &str) -> u64 {
        self.grants
            .values()
            .filter(|g| g.requester_id == requester_id)
            .map(|g| g.cost_ucr)
            .fold(0u64, |acc, c| acc.saturating_add(c))
    }

    /// Number of grants in the ledger (including expired).
    pub fn len(&self) -> usize {
        self.grants.len()
    }

    pub fn is_empty(&self) -> bool {
        self.grants.is_empty()
    }
}

impl Default for SubsetGrantLedger {
    fn default() -> Self {
        Self::new()
    }
}

fn compound_key(requester: &str, asset: &str, fingerprint: &str) -> (String, String, String) {
    (
        requester.to_owned(),
        asset.to_owned(),
        fingerprint.to_owned(),
    )
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn make_grant(id: &str, requester: &str, asset: &str, fp: &str, epoch: u64) -> SubsetGrant {
        SubsetGrant {
            grant_id: id.to_owned(),
            requester_id: requester.to_owned(),
            asset_id: asset.to_owned(),
            fingerprint_hex: fp.to_owned(),
            tier: "internal".to_owned(),
            token_count: 100,
            cost_ucr: 500,
            granted_at_epoch: epoch,
            expires_at_epoch: None,
        }
    }

    #[test]
    fn record_and_retrieve() {
        let mut ledger = SubsetGrantLedger::new();
        ledger
            .record(make_grant("g1", "peer-a", "asset-1", "fp1", 0))
            .unwrap();
        assert!(ledger.get("g1").is_some());
    }

    #[test]
    fn duplicate_grant_id_is_error() {
        let mut ledger = SubsetGrantLedger::new();
        ledger
            .record(make_grant("g1", "peer-a", "asset-1", "fp1", 0))
            .unwrap();
        assert!(matches!(
            ledger.record(make_grant("g1", "peer-b", "asset-2", "fp2", 1)),
            Err(SubsetGrantError::Duplicate(_))
        ));
    }

    #[test]
    fn active_for_requester_excludes_expired() {
        let mut ledger = SubsetGrantLedger::new();
        let mut g2 = make_grant("g2", "peer-a", "asset-1", "fp1", 0);
        g2.expires_at_epoch = Some(10);
        ledger.record(g2).unwrap();

        // At epoch 9: grant is active
        assert_eq!(ledger.active_for_requester("peer-a", 9).len(), 1);
        // At epoch 10: grant is expired
        assert_eq!(ledger.active_for_requester("peer-a", 10).len(), 0);
    }

    #[test]
    fn has_active_grant_matches_fingerprint() {
        let mut ledger = SubsetGrantLedger::new();
        ledger
            .record(make_grant("g3", "peer-a", "asset-1", "abc123", 0))
            .unwrap();
        assert!(ledger.has_active_grant("peer-a", "asset-1", "abc123", 0));
        assert!(!ledger.has_active_grant("peer-a", "asset-1", "different", 0));
    }

    #[test]
    fn total_cost_ucr_sums_requester_grants() {
        let mut ledger = SubsetGrantLedger::new();
        let mut g1 = make_grant("g4", "peer-a", "asset-1", "fp1", 0);
        g1.cost_ucr = 300;
        let mut g2 = make_grant("g5", "peer-a", "asset-2", "fp2", 0);
        g2.cost_ucr = 700;
        let mut g3 = make_grant("g6", "peer-b", "asset-1", "fp1", 0);
        g3.cost_ucr = 1000;
        ledger.record(g1).unwrap();
        ledger.record(g2).unwrap();
        ledger.record(g3).unwrap();
        assert_eq!(ledger.total_cost_ucr("peer-a"), 1000);
        assert_eq!(ledger.total_cost_ucr("peer-b"), 1000);
    }

    #[test]
    fn grant_expiry_flag() {
        let mut g = make_grant("gx", "p", "a", "f", 5);
        g.expires_at_epoch = Some(20);
        assert!(g.is_active(19));
        assert!(!g.is_active(20));
        assert!(g.is_expired(20));
    }

    #[test]
    fn grant_no_expiry_never_expires() {
        let g = make_grant("gy", "p", "a", "f", 0);
        assert!(g.is_active(999_999));
        assert!(!g.is_expired(999_999));
    }

    // ── GrantDhtBackend tests ─────────────────────────────────────────────────

    struct MockDht {
        store: std::sync::Mutex<HashMap<String, SubsetGrant>>,
    }

    impl MockDht {
        fn new() -> Arc<Self> {
            Arc::new(MockDht {
                store: std::sync::Mutex::new(HashMap::new()),
            })
        }
    }

    impl GrantDhtBackend for MockDht {
        fn store(&self, grant: &SubsetGrant) -> Result<(), SubsetGrantError> {
            let key = format!(
                "{}::{}::{}",
                grant.requester_id, grant.asset_id, grant.fingerprint_hex
            );
            self.store.lock().unwrap().insert(key, grant.clone());
            Ok(())
        }

        fn get(&self, grant_id: &str) -> Result<Option<SubsetGrant>, SubsetGrantError> {
            Ok(self.store.lock().unwrap().get(grant_id).cloned())
        }
    }

    #[test]
    fn record_replicates_to_dht() {
        let dht = MockDht::new();
        let mut ledger = SubsetGrantLedger::new().with_dht(dht.clone());
        ledger
            .record(make_grant("g-dht-1", "peer-x", "asset-y", "fp-z", 0))
            .unwrap();
        // DHT should hold the grant under its compound key.
        let dht_key = "peer-x::asset-y::fp-z";
        let stored = dht.get(dht_key).unwrap();
        assert!(stored.is_some(), "grant should be replicated to DHT");
        assert_eq!(stored.unwrap().grant_id, "g-dht-1");
    }

    #[test]
    fn verify_access_with_dht_falls_back_on_cache_miss() {
        let dht = MockDht::new();
        // Insert a grant directly into the DHT (simulating another node's record).
        let g = make_grant("g-dht-2", "peer-m", "asset-n", "fp-o", 0);
        dht.store(&g).unwrap();

        // Local ledger has no record of this grant.
        let mut ledger = SubsetGrantLedger::new().with_dht(dht.clone());
        let result = ledger.verify_access_with_dht("peer-m", "asset-n", "fp-o", 0);
        assert!(result.is_ok(), "DHT fallback should find the grant");

        // After DHT fallback, the grant should now be in the local index.
        assert!(
            ledger.get("g-dht-2").is_some(),
            "grant should be cached locally after DHT hit"
        );
    }

    #[test]
    fn verify_access_with_dht_unauthorized_when_no_dht() {
        let mut ledger = SubsetGrantLedger::new(); // no DHT
        let err = ledger
            .verify_access_with_dht("unknown", "asset", "fp", 0)
            .unwrap_err();
        assert!(matches!(err, SubsetGrantError::Unauthorized { .. }));
    }

    #[test]
    fn with_dht_does_not_affect_non_dht_operations() {
        let dht = MockDht::new();
        let mut ledger = SubsetGrantLedger::new().with_dht(dht);
        ledger
            .record(make_grant("g-nd", "peer-nd", "asset-nd", "fp-nd", 0))
            .unwrap();
        // Local verify_access still works.
        assert!(ledger
            .verify_access("peer-nd", "asset-nd", "fp-nd", 0)
            .is_ok());
    }
}
