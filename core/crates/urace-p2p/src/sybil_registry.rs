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
//!
//! # Ledger backing
//! When a `DoubleEntryLedger` is attached via `SybilRegistry::with_ledger`, every
//! collateral registration debits the peer's ledger account and credits
//! `collateral_escrow`. `apply_slash` reverses the escrow entry into `treasury`.
//! Peers with insufficient ledger balance cannot register collateral.

use std::collections::HashMap;
use std::sync::Arc;
use urace_economics::{AccountType, DoubleEntryLedger, LedgerEntry, LedgerError};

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

/// Error returned when a peer cannot register collateral.
#[derive(Debug, PartialEq)]
pub enum CollateralError {
    /// The peer's ledger balance is below the requested collateral amount.
    InsufficientCollateral(String),
    /// A ledger operation failed for a reason other than insufficient balance.
    LedgerError(String),
    /// The sybil registry rejected the record (e.g. collateral below minimum,
    /// duplicate pubkey, or collateral downgrade).
    RegistryError(String),
}

impl std::fmt::Display for CollateralError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CollateralError::InsufficientCollateral(m) => write!(f, "insufficient collateral: {m}"),
            CollateralError::LedgerError(m) => write!(f, "ledger error: {m}"),
            CollateralError::RegistryError(m) => write!(f, "registry error: {m}"),
        }
    }
}

/// Local sybil registry — tracks peer_id → collateral record.
pub struct SybilRegistry {
    records: HashMap<String, CollateralRecord>,
    min_collateral: u128,
    /// Reverse index: master_pubkey → peer_id already admitted under that key.
    pubkey_index: HashMap<String, String>,
    /// Optional double-entry ledger. When set, `register_with_ledger` enforces
    /// that the peer's account balance covers the collateral before admitting them.
    ledger: Option<Arc<DoubleEntryLedger>>,
}

/// Account name used as the escrow sink for staked collateral.
pub const COLLATERAL_ESCROW_ACCOUNT: &str = "collateral_escrow";
/// Account name used as the recipient when collateral is slashed.
pub const SLASH_TREASURY_ACCOUNT: &str = "treasury";

impl SybilRegistry {
    pub fn new(min_collateral: u128) -> Self {
        SybilRegistry {
            records: HashMap::new(),
            min_collateral,
            pubkey_index: HashMap::new(),
            ledger: None,
        }
    }

    /// Attach a `DoubleEntryLedger` so that collateral registrations are backed by
    /// real balance debits. The ledger must already have `collateral_escrow` and
    /// `treasury` accounts created before the first registration.
    pub fn with_ledger(mut self, ledger: Arc<DoubleEntryLedger>) -> Self {
        self.ledger = Some(ledger);
        self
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
            self.pubkey_index
                .insert(pubkey.clone(), record.peer_id.clone());
        }
        self.records.insert(record.peer_id.clone(), record);
        Ok(())
    }

    /// Register a peer with ledger-backed collateral enforcement.
    ///
    /// When a `DoubleEntryLedger` is attached (via `with_ledger`), this method:
    /// 1. Checks the peer's ledger account balance >= `collateral_ucr`.
    /// 2. Records a double-entry: debit peer account, credit `collateral_escrow`.
    /// 3. Only after the successful ledger entry admits the peer into the sybil registry.
    ///
    /// The peer account ID in the ledger is the `peer_id` string. The caller must
    /// create that account and seed it before calling this method. `collateral_escrow`
    /// and `treasury` accounts must also exist.
    ///
    /// When no ledger is attached, behaviour is identical to `register`.
    pub fn register_with_ledger(
        &mut self,
        record: CollateralRecord,
    ) -> Result<(), CollateralError> {
        if let Some(ref ledger) = self.ledger {
            let collateral_u64 = record.collateral_ucr as u64;
            let peer_balance = ledger.balance(&record.peer_id).unwrap_or(0);
            if (peer_balance as u128) < record.collateral_ucr {
                return Err(CollateralError::InsufficientCollateral(format!(
                    "peer {} has balance {} but needs {}",
                    record.peer_id, peer_balance, record.collateral_ucr
                )));
            }
            let entry = LedgerEntry::new(
                record.peer_id.clone(),
                COLLATERAL_ESCROW_ACCOUNT,
                collateral_u64,
                format!("sybil collateral stake for {}", record.peer_id),
                Some(format!("collateral:{}", record.peer_id)),
            );
            ledger.record(entry).map_err(|e| match e {
                LedgerError::InsufficientBalance => CollateralError::InsufficientCollateral(
                    format!("peer {} ledger balance insufficient", record.peer_id),
                ),
                other => CollateralError::LedgerError(format!("{:?}", other)),
            })?;
        }
        self.register(record)
            .map_err(CollateralError::RegistryError)
    }

    /// Slash a peer's collateral by `slash_amount_ucr`.
    ///
    /// When a ledger is attached, records: debit `collateral_escrow`, credit `treasury`.
    /// Then reduces the peer's registered collateral by `slash_amount_ucr`.
    /// If `slash_amount_ucr` >= the peer's current collateral the peer is withdrawn.
    pub fn apply_slash(
        &mut self,
        peer_id: &str,
        slash_amount_ucr: u128,
    ) -> Result<(), CollateralError> {
        let current = self.collateral_for(peer_id);
        if current == 0 {
            return Err(CollateralError::RegistryError(format!(
                "peer {} is not registered",
                peer_id
            )));
        }
        let actual_slash = slash_amount_ucr.min(current);

        if let Some(ref ledger) = self.ledger {
            let entry = LedgerEntry::new(
                COLLATERAL_ESCROW_ACCOUNT,
                SLASH_TREASURY_ACCOUNT,
                actual_slash as u64,
                format!("slash {} from {}", actual_slash, peer_id),
                Some(format!("slash:{}", peer_id)),
            );
            ledger.record(entry).map_err(|e| match e {
                LedgerError::InsufficientBalance => CollateralError::InsufficientCollateral(
                    format!("collateral_escrow has insufficient balance to slash"),
                ),
                other => CollateralError::LedgerError(format!("{:?}", other)),
            })?;
        }

        if actual_slash >= current {
            self.withdraw(peer_id);
        } else {
            if let Some(rec) = self.records.get_mut(peer_id) {
                rec.collateral_ucr -= actual_slash;
            }
        }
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
        reg.register(record_with_pubkey("peer-x", 1_000, "pubkey-abc"))
            .unwrap();
        let err = reg
            .register(record_with_pubkey("peer-y", 1_000, "pubkey-abc"))
            .unwrap_err();
        assert!(
            err.contains("already registered"),
            "second peer_id under same pubkey must fail"
        );
    }

    #[test]
    fn same_pubkey_same_peer_id_reregistration_ok() {
        let mut reg = SybilRegistry::new(1_000);
        reg.register(record_with_pubkey("peer-x", 1_000, "pubkey-abc"))
            .unwrap();
        reg.register(record_with_pubkey("peer-x", 2_000, "pubkey-abc"))
            .unwrap();
        assert!(reg.is_admitted("peer-x"));
    }

    #[test]
    fn withdraw_releases_pubkey_slot() {
        let mut reg = SybilRegistry::new(1_000);
        reg.register(record_with_pubkey("peer-x", 1_000, "pubkey-abc"))
            .unwrap();
        reg.withdraw("peer-x");
        // After withdrawal the pubkey slot is free — a new peer_id may register.
        reg.register(record_with_pubkey("peer-z", 1_000, "pubkey-abc"))
            .unwrap();
        assert!(reg.is_admitted("peer-z"));
    }

    #[test]
    fn distinct_pubkeys_independent() {
        let mut reg = SybilRegistry::new(1_000);
        reg.register(record_with_pubkey("peer-a", 1_000, "pubkey-111"))
            .unwrap();
        reg.register(record_with_pubkey("peer-b", 1_000, "pubkey-222"))
            .unwrap();
        assert!(reg.is_admitted("peer-a"));
        assert!(reg.is_admitted("peer-b"));
    }

    // ── Ledger-backed collateral tests ──────────────────────────────────────────

    fn setup_ledger_for_peer(peer_id: &str, balance: u64) -> Arc<DoubleEntryLedger> {
        let ledger = Arc::new(DoubleEntryLedger::new());
        ledger.create_account(peer_id, AccountType::Asset);
        ledger.create_account(COLLATERAL_ESCROW_ACCOUNT, AccountType::Liability);
        ledger.create_account(SLASH_TREASURY_ACCOUNT, AccountType::Revenue);
        if balance > 0 {
            ledger.seed_balance(peer_id, balance).unwrap();
        }
        ledger
    }

    #[test]
    fn zero_balance_peer_cannot_register_collateral() {
        let ledger = setup_ledger_for_peer("poor-peer", 0);
        let mut reg = SybilRegistry::new(1_000).with_ledger(Arc::clone(&ledger));
        let err = reg
            .register_with_ledger(record("poor-peer", 1_000))
            .unwrap_err();
        assert!(
            matches!(err, CollateralError::InsufficientCollateral(_)),
            "expected InsufficientCollateral, got {:?}",
            err
        );
        assert!(
            !reg.is_admitted("poor-peer"),
            "peer with zero balance must not be admitted"
        );
    }

    #[test]
    fn sufficient_balance_registers_and_debits_ledger() {
        let peer_id = "rich-peer";
        let collateral = 1_000u128;
        let ledger = setup_ledger_for_peer(peer_id, collateral as u64 + 500);
        let mut reg = SybilRegistry::new(1_000).with_ledger(Arc::clone(&ledger));

        reg.register_with_ledger(record(peer_id, collateral))
            .unwrap();

        assert!(
            reg.is_admitted(peer_id),
            "peer with sufficient balance must be admitted"
        );
        // Peer account debited by collateral amount.
        assert_eq!(
            ledger.balance(peer_id),
            Some(500),
            "peer balance must be reduced by collateral amount"
        );
        // collateral_escrow account credited.
        assert_eq!(
            ledger.balance(COLLATERAL_ESCROW_ACCOUNT),
            Some(collateral as u64),
            "collateral_escrow must be credited by the staked amount"
        );
    }
}
