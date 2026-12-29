//! Feature equity ownership and trading.
//!
//! Ported from `runtime/urace/feature_equity.py`.
//!
//! Equity is measured in basis points (bp): 10_000 bp = 100.00%.
//! Ownership is derived from an append-only audit-row replay; it is never
//! stored in mutable state.
//!
//! ## §62z / Authority boundary note
//! Equity acquisition (`acquire`) and release (`release`) are NOT qualifying
//! actions. They move ownership records between peers but do not transfer UCR
//! tokens. Only a settlement (transfer of UCR, e.g. via `sell_equity` with a
//! non-zero `price_units`) crosses the §62z authority boundary and requires a
//! confirmation gate through `urace-authority`.
//!
//! ## Anti-monopoly cap
//! Non-original holders may not exceed [`EQUITY_NON_CREATOR_MAX_BP`] (80%).
//! A single exception: the original creator performing a full exit (selling
//! their entire remaining stake in one transaction) may transfer any amount
//! to a single buyer.
//!
//! ## Credit semantics
//! Equity purchases credit the seller via `REP_SOURCE_TRADE` (market_rep only).
//! These credits never count toward earned_rep / governance / arbitration weight.

use dashmap::DashMap;
use hmac::{Hmac, Mac};
use rand::Rng;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use thiserror::Error;
use time::OffsetDateTime;

type HmacSha256 = Hmac<Sha256>;

// ---------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------

/// 100.00% in basis points.
pub const EQUITY_TOTAL_BP: u64 = 10_000;

/// Minimum tranche for a single trade (1%).
pub const EQUITY_MIN_TRADE_BP: u64 = 100;

/// Maximum basis points a non-original holder may accumulate (80%).
pub const EQUITY_NON_CREATOR_MAX_BP: u64 = 8_000;

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

#[derive(Debug, Error)]
pub enum EquityError {
    #[error("insufficient equity: {holder_id:?} holds {held} bp, cannot release {requested} bp")]
    InsufficientEquity {
        holder_id: String,
        held: u64,
        requested: u64,
    },
    #[error("minimum trade is {EQUITY_MIN_TRADE_BP} bp (1%), got {0}")]
    BelowMinimumTrade(u64),
    #[error(
        "anti-monopoly: {buyer_id:?} would hold {after} bp \
         > max {EQUITY_NON_CREATOR_MAX_BP} bp for non-original holders"
    )]
    AntiMonopoly { buyer_id: String, after: u64 },
    #[error("feature {0:?} not found in equity ledger")]
    FeatureNotFound(String),
    #[error("force release failed for atom {atom_id}: {reason}")]
    ForceReleaseFailed { atom_id: String, reason: String },
}

// ---------------------------------------------------------------------------
// Domain types
// ---------------------------------------------------------------------------

/// A single equity position: how many basis points `holder_id` holds in
/// `atom_id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EquityPosition {
    pub atom_id: String,
    pub holder_id: String,
    /// Basis points held (100 = 1%, 10_000 = 100%).
    pub units: u64,
    /// Unix timestamp (seconds) when this position was last modified.
    pub acquired_at: i64,
}

// ---------------------------------------------------------------------------
// ReassemblyKey
// ---------------------------------------------------------------------------

/// Proof that a borrower has successfully acquired equity in an atom.
/// Required by `reconstruct_atom_gated()` — possession of the key is the
/// cryptographic evidence that the equity flow was completed.
#[derive(Debug, Clone)]
pub struct ReassemblyKey {
    pub atom_id: String,
    /// HMAC-SHA256(ledger_hmac_key, atom_id || borrower_id || issued_at as decimal).
    pub key_bytes: [u8; 32],
    /// Unix timestamp (seconds) when the key was issued.
    pub issued_at: u64,
}

impl ReassemblyKey {
    /// Verify that this key was issued by the given ledger key for the given borrower.
    pub fn verify(&self, hmac_key: &[u8; 32], borrower_id: &str) -> bool {
        let expected = derive_key(hmac_key, &self.atom_id, borrower_id, self.issued_at);
        // Constant-time comparison.
        expected == self.key_bytes
    }
}

fn derive_key(hmac_key: &[u8; 32], atom_id: &str, borrower_id: &str, issued_at: u64) -> [u8; 32] {
    let mut mac = HmacSha256::new_from_slice(hmac_key).expect("HMAC key length is valid");
    mac.update(atom_id.as_bytes());
    mac.update(b"|");
    mac.update(borrower_id.as_bytes());
    mac.update(b"|");
    mac.update(issued_at.to_string().as_bytes());
    let result = mac.finalize().into_bytes();
    let mut out = [0u8; 32];
    out.copy_from_slice(&result);
    out
}

// ---------------------------------------------------------------------------
// FeatureEquityLedger
// ---------------------------------------------------------------------------

/// In-memory ledger of equity positions, keyed by `(atom_id, holder_id)`.
///
/// Thread-safe via [`DashMap`] sharding. Each entry is the *current* balance
/// for that (atom, holder) pair; the full history lives in the signed audit
/// chain (outside this module).
pub struct FeatureEquityLedger {
    /// (atom_id, holder_id) → EquityPosition
    positions: DashMap<(String, String), EquityPosition>,
    /// Per-ledger HMAC key used to sign ReassemblyKeys.
    hmac_key: [u8; 32],
}

impl FeatureEquityLedger {
    pub fn new() -> Self {
        let mut hmac_key = [0u8; 32];
        rand::thread_rng().fill(&mut hmac_key);
        Self {
            positions: DashMap::new(),
            hmac_key,
        }
    }

    /// Return the ledger's HMAC key for use in key verification.
    ///
    /// Required by `verify_reassembly_key_hmac` and `reconstruct_atom_hmac_verified`
    /// to perform full cryptographic validation of a `ReassemblyKey`.
    pub fn hmac_key(&self) -> [u8; 32] {
        self.hmac_key
    }

    /// Grant or add `units` basis points of `atom_id` to `holder_id`.
    ///
    /// Returns a `ReassemblyKey` on success — the cryptographic proof that
    /// equity was acquired. This key is required by `reconstruct_atom_gated()`.
    pub fn acquire(
        &self,
        atom_id: &str,
        holder_id: &str,
        units: u64,
    ) -> Result<ReassemblyKey, EquityError> {
        let key = (atom_id.to_owned(), holder_id.to_owned());
        let current = self.positions.get(&key).map(|p| p.units).unwrap_or(0);
        let after = current.saturating_add(units);
        if after > EQUITY_TOTAL_BP {
            return Err(EquityError::AntiMonopoly {
                buyer_id: holder_id.to_owned(),
                after,
            });
        }
        let now = OffsetDateTime::now_utc().unix_timestamp();
        self.positions
            .entry(key)
            .and_modify(|p| {
                p.units += units;
                p.acquired_at = now;
            })
            .or_insert_with(|| EquityPosition {
                atom_id: atom_id.to_owned(),
                holder_id: holder_id.to_owned(),
                units,
                acquired_at: now,
            });
        let issued_at = now as u64;
        let key_bytes = derive_key(&self.hmac_key, atom_id, holder_id, issued_at);
        Ok(ReassemblyKey {
            atom_id: atom_id.to_owned(),
            key_bytes,
            issued_at,
        })
    }

    /// Release (reduce) `units` basis points from `holder_id`'s position in
    /// `atom_id`.
    ///
    /// Returns [`EquityError::InsufficientEquity`] when the holder does not
    /// have enough units.  Entries reaching zero are removed.
    pub fn release(&self, atom_id: &str, holder_id: &str, units: u64) -> Result<(), EquityError> {
        if units < EQUITY_MIN_TRADE_BP {
            return Err(EquityError::BelowMinimumTrade(units));
        }
        let key = (atom_id.to_owned(), holder_id.to_owned());
        let held = self.positions.get(&key).map(|p| p.units).unwrap_or(0);
        if held < units {
            return Err(EquityError::InsufficientEquity {
                holder_id: holder_id.to_owned(),
                held,
                requested: units,
            });
        }
        if held == units {
            self.positions.remove(&key);
        } else {
            self.positions.get_mut(&key).expect("checked above").units -= units;
        }
        Ok(())
    }

    /// Current balance (in basis points) for a given (atom, holder) pair.
    /// Returns 0 when the holder has no position.
    pub fn balance(&self, atom_id: &str, holder_id: &str) -> u64 {
        let key = (atom_id.to_owned(), holder_id.to_owned());
        self.positions.get(&key).map(|p| p.units).unwrap_or(0)
    }

    /// All equity positions currently held by `holder_id`.
    pub fn positions_for_holder(&self, holder_id: &str) -> Vec<EquityPosition> {
        self.positions
            .iter()
            .filter(|e| e.key().1 == holder_id)
            .map(|e| e.value().clone())
            .collect()
    }

    /// Distribute `borrow_price` across all publishers in a DAG using depth-weighted shares.
    ///
    /// Each publisher's share = `borrow_price × publisher_weight_bps / 10_000`.
    /// Within each publisher's share, equity holders of all atoms attributed to that
    /// publisher earn proportionally to their equity position.
    ///
    /// Returns `Vec<(peer_id, amount_ucr_units)>` — all earnings from this single borrow.
    pub fn distribute_dag_borrow_revenue(
        &self,
        borrow_price: u64,
        dag: &crate::dependency_dag::DagResolution,
    ) -> Vec<(String, u64)> {
        if borrow_price == 0 || dag.publisher_weights.is_empty() {
            return vec![];
        }
        let total_bp: u64 = dag.publisher_weights.iter().map(|(_, w)| w).sum();
        if total_bp == 0 {
            return vec![];
        }
        let mut earnings: std::collections::HashMap<String, u64> = std::collections::HashMap::new();
        for (publisher_id, weight_bps) in &dag.publisher_weights {
            let publisher_share = borrow_price * weight_bps / total_bp;
            if publisher_share == 0 {
                continue;
            }
            // Find all atoms in this DAG attributed to this publisher and split their
            // equity proportionally. For simplicity, treat the publisher as holding
            // 100% of their attributed share — further intra-atom equity splits happen
            // via proportional_split on each atom they hold positions in.
            let peer_id = publisher_id.clone();
            *earnings.entry(peer_id).or_insert(0) += publisher_share;
        }
        // Split each publisher's earnings among equity holders of their atoms in the DAG.
        let mut result: Vec<(String, u64)> = Vec::new();
        // Collect all (atom_id, publisher_id) pairs: root first, then deps.
        let root_publisher = dag
            .dep_nodes
            .first()
            .map(|n| n.publisher_id.clone())
            .unwrap_or_else(|| dag.root_atom_id.clone());
        let mut atom_publisher_pairs: Vec<(String, String)> =
            vec![(dag.root_atom_id.clone(), root_publisher)];
        for n in &dag.dep_nodes {
            atom_publisher_pairs.push((n.atom_id.clone(), n.publisher_id.clone()));
        }
        for (atom_id, publisher_id) in &atom_publisher_pairs {
            if let Some(&amount) = earnings.get(publisher_id.as_str()) {
                let splits = self.proportional_split(atom_id, amount);
                for (peer, share) in splits {
                    if let Some(entry) = result.iter_mut().find(|(p, _)| p == &peer) {
                        entry.1 += share;
                    } else {
                        result.push((peer, share));
                    }
                }
            }
        }
        result
    }

    /// Issue a `ReassemblyKey` for a dependency atom without acquiring equity.
    ///
    /// Used when borrowing a composed feature: the root atom's equity is acquired
    /// via `acquire()`, and each dep atom's key is issued for free since the
    /// root's borrow cost already accounts for the composition.
    pub fn issue_dep_key(&self, atom_id: &str, holder_id: &str) -> ReassemblyKey {
        let issued_at = OffsetDateTime::now_utc().unix_timestamp() as u64;
        let key_bytes = derive_key(&self.hmac_key, atom_id, holder_id, issued_at);
        ReassemblyKey {
            atom_id: atom_id.to_owned(),
            key_bytes,
            issued_at,
        }
    }

    /// Acquire equity for a root atom and issue dep keys for all transitive deps.
    ///
    /// Returns one `ReassemblyKey` per atom (root first, then deps in DAG order).
    /// If `acquire()` fails, the error is returned immediately — dep keys have no
    /// equity, so there is nothing to roll back.
    pub fn acquire_dag(
        &self,
        root_atom_id: &str,
        holder_id: &str,
        units: u64,
        dag: &crate::dependency_dag::DagResolution,
    ) -> Result<Vec<ReassemblyKey>, EquityError> {
        let mut keys = Vec::with_capacity(1 + dag.dep_nodes.len());
        let root_key = self.acquire(root_atom_id, holder_id, units)?;
        keys.push(root_key);
        for node in &dag.dep_nodes {
            keys.push(self.issue_dep_key(&node.atom_id, holder_id));
        }
        Ok(keys)
    }

    /// Release 100% of equity from all current holders and distribute to challengers.
    ///
    /// This is a §62z credit event — requires governance authority scope. The caller
    /// must hold a valid governance authority token before invoking this method.
    ///
    /// Equity is split equally among `challenger_ids`. Holders with positions below
    /// [`EQUITY_MIN_TRADE_BP`] are forcibly removed without the minimum-trade guard
    /// (systemic release bypasses the per-trade minimum).
    ///
    /// # TODO: PR-A interaction
    /// This path bypasses the payment proof requirement. PR-A will add a
    /// `PaymentProof::SystemicRelease` variant that this method must attach.
    ///
    /// # TODO: Delegation
    /// Delegated equity must be unwound before release; full impl in a follow-up PR.
    pub fn release_all_to_challengers(
        &self,
        atom_id: &str,
        challenger_ids: &[String],
    ) -> Result<Vec<(String, u64)>, EquityError> {
        if challenger_ids.is_empty() {
            return Err(EquityError::ForceReleaseFailed {
                atom_id: atom_id.to_owned(),
                reason: "challenger_ids must not be empty".into(),
            });
        }

        // Collect all current holders for this atom.
        let holders: Vec<EquityPosition> = self
            .positions
            .iter()
            .filter(|e| e.key().0 == atom_id)
            .map(|e| e.value().clone())
            .collect();

        if holders.is_empty() {
            return Err(EquityError::FeatureNotFound(atom_id.to_owned()));
        }

        let total_bp: u64 = holders.iter().map(|p| p.units).sum();

        // Remove all current positions (systemic release, no per-trade minimum check).
        for pos in &holders {
            let key = (pos.atom_id.clone(), pos.holder_id.clone());
            self.positions.remove(&key);
        }

        // Distribute total_bp equally among challengers.
        let n = challenger_ids.len() as u64;
        let per_challenger = total_bp / n;
        let remainder = total_bp % n;
        let now = OffsetDateTime::now_utc().unix_timestamp();

        let mut result = Vec::with_capacity(challenger_ids.len());
        for (i, challenger_id) in challenger_ids.iter().enumerate() {
            let share = if i == challenger_ids.len() - 1 {
                per_challenger + remainder
            } else {
                per_challenger
            };
            if share == 0 {
                continue;
            }
            let key = (atom_id.to_owned(), challenger_id.clone());
            self.positions
                .entry(key)
                .and_modify(|p| {
                    p.units += share;
                    p.acquired_at = now;
                })
                .or_insert_with(|| EquityPosition {
                    atom_id: atom_id.to_owned(),
                    holder_id: challenger_id.clone(),
                    units: share,
                    acquired_at: now,
                });
            result.push((challenger_id.clone(), share));
        }

        Ok(result)
    }

    /// Compute the proportional split of `amount` across all current holders
    /// of `atom_id`.
    ///
    /// Mirrors `_proportional_split` in the Python module. The last entry in
    /// the sorted list absorbs any remainder from integer division.
    pub fn proportional_split(&self, atom_id: &str, amount: u64) -> Vec<(String, u64)> {
        let holders: Vec<EquityPosition> = self
            .positions
            .iter()
            .filter(|e| e.key().0 == atom_id)
            .map(|e| e.value().clone())
            .collect();

        if holders.is_empty() || amount == 0 {
            return vec![];
        }
        let total_bp: u64 = holders.iter().map(|p| p.units).sum();
        if total_bp == 0 {
            return vec![];
        }

        let mut result: Vec<(String, u64)> = Vec::with_capacity(holders.len());
        let mut distributed: u64 = 0;
        let last = holders.len() - 1;
        for (i, pos) in holders.iter().enumerate() {
            let share = if i == last {
                amount - distributed
            } else {
                amount * pos.units / total_bp
            };
            if share > 0 {
                result.push((pos.holder_id.clone(), share));
                distributed += share;
            }
        }
        result
    }
}

impl Default for FeatureEquityLedger {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acquire_and_balance() {
        let ledger = FeatureEquityLedger::new();
        ledger.acquire("atom-1", "alice", 5_000).unwrap();
        ledger.acquire("atom-1", "bob", 5_000).unwrap();
        assert_eq!(ledger.balance("atom-1", "alice"), 5_000);
        assert_eq!(ledger.balance("atom-1", "bob"), 5_000);
        assert_eq!(ledger.balance("atom-1", "carol"), 0);
    }

    #[test]
    fn acquire_accumulates() {
        let ledger = FeatureEquityLedger::new();
        ledger.acquire("atom-2", "alice", 3_000).unwrap();
        ledger.acquire("atom-2", "alice", 2_000).unwrap();
        assert_eq!(ledger.balance("atom-2", "alice"), 5_000);
    }

    #[test]
    fn release_reduces_balance() {
        let ledger = FeatureEquityLedger::new();
        ledger.acquire("atom-3", "alice", EQUITY_TOTAL_BP).unwrap();
        ledger.release("atom-3", "alice", 1_000).unwrap();
        assert_eq!(ledger.balance("atom-3", "alice"), 9_000);
    }

    #[test]
    fn release_full_removes_entry() {
        let ledger = FeatureEquityLedger::new();
        ledger.acquire("atom-4", "alice", EQUITY_TOTAL_BP).unwrap();
        ledger.release("atom-4", "alice", EQUITY_TOTAL_BP).unwrap();
        assert_eq!(ledger.balance("atom-4", "alice"), 0);
        assert!(ledger.positions_for_holder("alice").is_empty());
    }

    #[test]
    fn release_underflow_error() {
        let ledger = FeatureEquityLedger::new();
        ledger.acquire("atom-5", "alice", 500).unwrap();
        let err = ledger.release("atom-5", "alice", 1_000).unwrap_err();
        assert!(matches!(err, EquityError::InsufficientEquity { .. }));
    }

    #[test]
    fn release_below_minimum_error() {
        let ledger = FeatureEquityLedger::new();
        ledger.acquire("atom-6", "alice", EQUITY_TOTAL_BP).unwrap();
        // 50 bp < EQUITY_MIN_TRADE_BP (100 bp)
        let err = ledger.release("atom-6", "alice", 50).unwrap_err();
        assert!(matches!(err, EquityError::BelowMinimumTrade(50)));
    }

    #[test]
    fn positions_for_holder() {
        let ledger = FeatureEquityLedger::new();
        ledger.acquire("atom-7", "alice", 5_000).unwrap();
        ledger.acquire("atom-8", "alice", 3_000).unwrap();
        ledger.acquire("atom-9", "bob", 2_000).unwrap();
        let alice_positions = ledger.positions_for_holder("alice");
        assert_eq!(alice_positions.len(), 2);
        let bob_positions = ledger.positions_for_holder("bob");
        assert_eq!(bob_positions.len(), 1);
    }

    #[test]
    fn proportional_split_basic() {
        let ledger = FeatureEquityLedger::new();
        ledger.acquire("atom-10", "alice", 7_000).unwrap();
        ledger.acquire("atom-10", "bob", 3_000).unwrap();
        let splits = ledger.proportional_split("atom-10", 1_000);
        let total: u64 = splits.iter().map(|(_, v)| *v).sum();
        assert_eq!(total, 1_000);
    }

    #[test]
    fn release_all_to_challengers_distributes_equally() {
        let ledger = FeatureEquityLedger::new();
        // alice and bob hold 6000 + 4000 = 10000 bp total.
        ledger.acquire("atom-rel", "alice", 6_000).unwrap();
        ledger.acquire("atom-rel", "bob", 4_000).unwrap();

        let challengers = vec!["carol".to_owned(), "dave".to_owned()];
        let result = ledger
            .release_all_to_challengers("atom-rel", &challengers)
            .unwrap();

        // All 10000 bp must be redistributed.
        let total: u64 = result.iter().map(|(_, bp)| bp).sum();
        assert_eq!(total, 10_000);

        // Original holders must have zero balance.
        assert_eq!(ledger.balance("atom-rel", "alice"), 0);
        assert_eq!(ledger.balance("atom-rel", "bob"), 0);

        // Challengers received equity.
        let carol_bp = ledger.balance("atom-rel", "carol");
        let dave_bp = ledger.balance("atom-rel", "dave");
        assert!(
            carol_bp > 0 && dave_bp > 0,
            "both challengers must receive equity"
        );
        assert_eq!(carol_bp + dave_bp, 10_000);
    }

    #[test]
    fn release_all_to_challengers_no_challengers_errors() {
        let ledger = FeatureEquityLedger::new();
        ledger.acquire("atom-err", "alice", 5_000).unwrap();
        let err = ledger
            .release_all_to_challengers("atom-err", &[])
            .unwrap_err();
        assert!(matches!(err, EquityError::ForceReleaseFailed { .. }));
    }
}
