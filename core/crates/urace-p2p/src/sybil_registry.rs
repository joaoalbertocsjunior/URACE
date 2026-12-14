//! M25-ext — Cross-node sybil registry.
//!
//! Local sybil registry that tracks peer_id → collateral record and can be queried
//! for admission decisions. Designed to be sync-able to a DHT for cross-node sybil
//! resistance; the DHT sync path is wired in Phase 3-D.
//!
//! # Design
//! Each peer must stake at least `min_collateral` UCR to be admitted.
//! Registration is idempotent: re-registering with higher or equal collateral
//! updates the record; re-registering with lower collateral is rejected.
//! `export_snapshot()` returns a sorted Vec ready for Merkle-compatible hashing.
//!
//! # Identity binding
//! When `CollateralRecord.master_pubkey` is set, the registry enforces that one
//! public key maps to at most one `peer_id`. Attempting to register a second
//! peer_id under the same pubkey is rejected. This closes the peer-cap circumvention
//! gap: N identities now require N distinct keypairs (each subject to collateral).

use std::collections::HashMap;

/// A collateral record for a single peer.
#[derive(Debug, Clone)]
pub struct CollateralRecord {
    pub peer_id: String,
    pub collateral_ucr: u128,
    pub registered_at: u64,
    pub subnet: Option<String>,
    /// Ed25519 public key hex that this peer_id was derived from.
    /// When set, the registry enforces one pubkey → one peer_id.
    pub master_pubkey: Option<String>,
}

/// Local sybil registry — tracks peer_id → collateral record.
pub struct SybilRegistry {
    records: HashMap<String, CollateralRecord>,
    min_collateral: u128,
    /// Reverse index: master_pubkey → peer_id already admitted under that key.
    pubkey_index: HashMap<String, String>,
}

impl SybilRegistry {
    pub fn new(min_collateral: u128) -> Self {
        SybilRegistry {
            records: HashMap::new(),
            min_collateral,
            pubkey_index: HashMap::new(),
        }
    }

    /// Register a peer.
    ///
    /// Returns `Err` if:
    /// - `record.collateral_ucr < min_collateral`
    /// - The peer is already registered with HIGHER collateral (downgrade rejected)
    /// - `master_pubkey` is set and already registered under a different `peer_id`
    ///
    /// Idempotent: re-registration with equal or greater collateral succeeds and
    /// updates the record (e.g. to refresh `registered_at` or update subnet).
    pub fn register(&mut self, record: CollateralRecord) -> Result<(), String> {
        if record.collateral_ucr < self.min_collateral {
            return Err(format!(
                "peer {} has insufficient collateral: {} < {}",
                record.peer_id, record.collateral_ucr, self.min_collateral
            ));
        }
        if let Some(existing) = self.records.get(&record.peer_id) {
            if record.collateral_ucr < existing.collateral_ucr {
                return Err(format!(
                    "peer {} cannot reduce collateral from {} to {}",
                    record.peer_id, existing.collateral_ucr, record.collateral_ucr
                ));
            }
        }
        // Enforce one pubkey → one peer_id.
        if let Some(ref pubkey) = record.master_pubkey {
            if let Some(existing_peer) = self.pubkey_index.get(pubkey) {
                if existing_peer != &record.peer_id {
                    return Err(format!(
                        "pubkey {} already registered under peer_id {}; cannot register new peer_id {}",
                        pubkey, existing_peer, record.peer_id
                    ));
                }
            }
            self.pubkey_index.insert(pubkey.clone(), record.peer_id.clone());
        }
        self.records.insert(record.peer_id.clone(), record);
        Ok(())
    }

    /// Remove a peer from the registry (collateral released or slashed).
    pub fn withdraw(&mut self, peer_id: &str) {
        if let Some(record) = self.records.remove(peer_id) {
            if let Some(pubkey) = record.master_pubkey {
                self.pubkey_index.remove(&pubkey);
            }
        }
    }

    /// Returns the staked collateral for `peer_id`, or 0 for unknown peers.
    pub fn collateral_for(&self, peer_id: &str) -> u128 {
        self.records
            .get(peer_id)
            .map(|r| r.collateral_ucr)
            .unwrap_or(0)
    }

    /// Returns true iff `peer_id` is registered with sufficient collateral.
    pub fn is_admitted(&self, peer_id: &str) -> bool {
        self.records
            .get(peer_id)
            .map(|r| r.collateral_ucr >= self.min_collateral)
            .unwrap_or(false)
    }

    /// Count peers registered in the given subnet (exact string match on `subnet` field).
    pub fn peers_in_subnet(&self, subnet: &str) -> usize {
        self.records
            .values()
            .filter(|r| r.subnet.as_deref() == Some(subnet))
            .count()
    }

    /// Total number of registered peers.
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// True when no peers are registered.
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// Export a sorted snapshot of all records for DHT sync / Merkle hashing.
    ///
    /// Records are sorted by `peer_id` for deterministic ordering.
    pub fn export_snapshot(&self) -> Vec<CollateralRecord> {
        let mut v: Vec<_> = self.records.values().cloned().collect();
        v.sort_by(|a, b| a.peer_id.cmp(&b.peer_id));
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(peer_id: &str, collateral: u128) -> CollateralRecord {
        CollateralRecord {
            peer_id: peer_id.to_string(),
            collateral_ucr: collateral,
            registered_at: 1_000,
            subnet: None,
            master_pubkey: None,
        }
    }

    fn record_with_pubkey(peer_id: &str, collateral: u128, pubkey: &str) -> CollateralRecord {
        CollateralRecord {
            peer_id: peer_id.to_string(),
            collateral_ucr: collateral,
            registered_at: 1_000,
            subnet: None,
            master_pubkey: Some(pubkey.to_string()),
        }
    }

    #[test]
    fn register_above_min_admitted() {
        let mut reg = SybilRegistry::new(1_000);
        reg.register(record("peer-a", 1_000)).unwrap();
        assert!(reg.is_admitted("peer-a"));
    }

    #[test]
    fn register_below_min_rejected() {
        let mut reg = SybilRegistry::new(1_000);
        let err = reg.register(record("peer-b", 999)).unwrap_err();
        assert!(err.contains("insufficient collateral"));
        assert!(!reg.is_admitted("peer-b"));
    }

    #[test]
    fn withdraw_removes_peer() {
        let mut reg = SybilRegistry::new(1_000);
        reg.register(record("peer-c", 1_000)).unwrap();
        reg.withdraw("peer-c");
        assert!(!reg.is_admitted("peer-c"));
    }

    #[test]
    fn re_register_equal_collateral_ok() {
        let mut reg = SybilRegistry::new(1_000);
        reg.register(record("peer-d", 1_000)).unwrap();
        reg.register(record("peer-d", 1_000)).unwrap();
        assert_eq!(reg.len(), 1);
    }

    #[test]
    fn re_register_higher_collateral_ok() {
        let mut reg = SybilRegistry::new(1_000);
        reg.register(record("peer-e", 1_000)).unwrap();
        reg.register(record("peer-e", 2_000)).unwrap();
        assert!(reg.is_admitted("peer-e"));
    }

    #[test]
    fn re_register_lower_collateral_rejected() {
        let mut reg = SybilRegistry::new(1_000);
        reg.register(record("peer-f", 2_000)).unwrap();
        let err = reg.register(record("peer-f", 1_000)).unwrap_err();
        assert!(err.contains("cannot reduce collateral"));
    }

    #[test]
    fn peers_in_subnet_counts_correctly() {
        let mut reg = SybilRegistry::new(1_000);
        let mut r1 = record("peer-g", 1_000);
        r1.subnet = Some("10.0.0".to_string());
        let mut r2 = record("peer-h", 1_000);
        r2.subnet = Some("10.0.0".to_string());
        let r3 = record("peer-i", 1_000);
        reg.register(r1).unwrap();
        reg.register(r2).unwrap();
        reg.register(r3).unwrap();
        assert_eq!(reg.peers_in_subnet("10.0.0"), 2);
        assert_eq!(reg.peers_in_subnet("192.168.0"), 0);
    }

    #[test]
    fn export_snapshot_sorted() {
        let mut reg = SybilRegistry::new(1_000);
        reg.register(record("zzz", 1_000)).unwrap();
        reg.register(record("aaa", 1_000)).unwrap();
        reg.register(record("mmm", 1_000)).unwrap();
        let snapshot = reg.export_snapshot();
        assert_eq!(snapshot[0].peer_id, "aaa");
        assert_eq!(snapshot[1].peer_id, "mmm");
        assert_eq!(snapshot[2].peer_id, "zzz");
    }

    #[test]
    fn unknown_peer_not_admitted() {
        let reg = SybilRegistry::new(1_000);
        assert!(!reg.is_admitted("nobody"));
    }

    #[test]
    fn same_pubkey_second_peer_id_rejected() {
        let mut reg = SybilRegistry::new(1_000);
        reg.register(record_with_pubkey("peer-x", 1_000, "pubkey-abc")).unwrap();
        let err = reg
            .register(record_with_pubkey("peer-y", 1_000, "pubkey-abc"))
            .unwrap_err();
        assert!(err.contains("already registered"), "second peer_id under same pubkey must fail");
    }

    #[test]
    fn same_pubkey_same_peer_id_reregistration_ok() {
        let mut reg = SybilRegistry::new(1_000);
        reg.register(record_with_pubkey("peer-x", 1_000, "pubkey-abc")).unwrap();
        reg.register(record_with_pubkey("peer-x", 2_000, "pubkey-abc")).unwrap();
        assert!(reg.is_admitted("peer-x"));
    }

    #[test]
    fn withdraw_releases_pubkey_slot() {
        let mut reg = SybilRegistry::new(1_000);
        reg.register(record_with_pubkey("peer-x", 1_000, "pubkey-abc")).unwrap();
        reg.withdraw("peer-x");
        // After withdrawal the pubkey slot is free — a new peer_id may register.
        reg.register(record_with_pubkey("peer-z", 1_000, "pubkey-abc")).unwrap();
        assert!(reg.is_admitted("peer-z"));
    }

    #[test]
    fn distinct_pubkeys_independent() {
        let mut reg = SybilRegistry::new(1_000);
        reg.register(record_with_pubkey("peer-a", 1_000, "pubkey-111")).unwrap();
        reg.register(record_with_pubkey("peer-b", 1_000, "pubkey-222")).unwrap();
        assert!(reg.is_admitted("peer-a"));
        assert!(reg.is_admitted("peer-b"));
    }
}
