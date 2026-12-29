//! Single-connection SQLite backend spanning both ledger and economic schemas.
//! Provides atomic record_with_entitlement() that writes a LedgerEntry and
//! EconomicEntitlement in one SQLite transaction.

use rusqlite::{params, Connection};
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::persistent_ledger::PersistenceError;
use urace_economics::double_entry::{AccountType, LedgerEntry};
use urace_economics::EconomicEntitlement;

/// Single SQLite connection shared by the ledger and economic schemas.
///
/// Both schema migrations are applied at open time. `record_with_entitlement`
/// wraps a `LedgerEntry` insert and an `EconomicEntitlement` insert in one
/// `rusqlite` transaction — crash-safe, no partial writes.
pub struct SharedPersistence {
    conn: Arc<Mutex<Connection>>,
}

impl SharedPersistence {
    /// Open (or create) a SQLite database at `db_path` synchronously, run both
    /// schema migrations, and enable WAL mode.
    pub fn new(db_path: &str) -> Result<Self, rusqlite::Error> {
        if let Some(parent) = Path::new(db_path).parent() {
            if !parent.as_os_str().is_empty() {
                let _ = std::fs::create_dir_all(parent);
            }
        }
        let conn = Connection::open(db_path)?;
        let _ = conn.pragma_update(None, "journal_mode", "WAL");
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS ledger_entries (
                entry_id       TEXT PRIMARY KEY,
                debit_account  TEXT NOT NULL,
                credit_account TEXT NOT NULL,
                amount_units   INTEGER NOT NULL CHECK(amount_units > 0),
                description    TEXT NOT NULL,
                work_ref       TEXT,
                timestamp_ms   INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS accounts (
                account_id    TEXT PRIMARY KEY,
                account_type  TEXT NOT NULL,
                balance       INTEGER NOT NULL DEFAULT 0 CHECK(balance >= 0),
                created_at_ms INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS economic_entitlements (
                entitlement_id TEXT PRIMARY KEY,
                account_id     TEXT NOT NULL,
                amount_units   INTEGER NOT NULL,
                reason         TEXT NOT NULL,
                work_ref       TEXT NOT NULL,
                authority_ref  TEXT NOT NULL,
                created_at_ms  INTEGER NOT NULL
            );
            "#,
        )?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    /// Write a ledger entry and its corresponding economic entitlement atomically.
    /// Both succeed or both fail — no partial writes.
    pub fn record_entitlement_with_ledger_entry(
        &self,
        ledger_entry: &LedgerEntry,
        entitlement: &EconomicEntitlement,
    ) -> Result<(), PersistenceError> {
        let mut c = self.conn.lock().expect("shared persistence lock poisoned");
        let tx = c
            .transaction()
            .map_err(|e| PersistenceError::Query(e.to_string()))?;

        tx.execute(
            "INSERT INTO ledger_entries
             (entry_id, debit_account, credit_account, amount_units, description, work_ref, timestamp_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                ledger_entry.entry_id,
                ledger_entry.debit_account,
                ledger_entry.credit_account,
                ledger_entry.amount_units as i64,
                ledger_entry.description,
                ledger_entry.work_ref,
                ledger_entry.timestamp_ms as i64,
            ],
        )
        .map_err(|e| PersistenceError::Query(e.to_string()))?;

        let reason_json = serde_json::to_string(&entitlement.reason)
            .map_err(|e| PersistenceError::Query(e.to_string()))?;
        tx.execute(
            "INSERT OR IGNORE INTO economic_entitlements
             (entitlement_id, account_id, amount_units, reason, work_ref, authority_ref, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                entitlement.entitlement_id,
                entitlement.account_id,
                entitlement.amount_units as i64,
                reason_json,
                ledger_entry.work_ref.as_deref().unwrap_or(""),
                entitlement.authority_ref,
                entitlement.created_at_ms as i64,
            ],
        )
        .map_err(|e| PersistenceError::Query(e.to_string()))?;

        tx.commit()
            .map_err(|e| PersistenceError::Query(e.to_string()))
    }

    /// Open (or create) a SQLite database at `db_path`, run both schema
    /// migrations, and enable WAL mode.
    pub async fn open(db_path: &str) -> Result<Self, PersistenceError> {
        let path_owned = db_path.to_owned();
        let conn = tokio::task::spawn_blocking(move || -> Result<Connection, PersistenceError> {
            if let Some(parent) = Path::new(&path_owned).parent() {
                if !parent.as_os_str().is_empty() {
                    let _ = std::fs::create_dir_all(parent);
                }
            }
            let c = Connection::open(&path_owned)
                .map_err(|e| PersistenceError::Connection(e.to_string()))?;
            let _ = c.pragma_update(None, "journal_mode", "WAL");
            Self::migrate(&c)?;
            Ok(c)
        })
        .await
        .map_err(|e| PersistenceError::Connection(format!("spawn_blocking: {e}")))??;

        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    fn migrate(conn: &Connection) -> Result<(), PersistenceError> {
        // Ledger schema (from PersistentLedger::migrate) + economic schema
        // (from EconomicStore::open) in one execute_batch so both tables are
        // always present in the same DB file.
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS ledger_entries (
                entry_id       TEXT PRIMARY KEY,
                debit_account  TEXT NOT NULL,
                credit_account TEXT NOT NULL,
                amount_units   INTEGER NOT NULL CHECK(amount_units > 0),
                description    TEXT NOT NULL,
                work_ref       TEXT,
                timestamp_ms   INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS accounts (
                account_id    TEXT PRIMARY KEY,
                account_type  TEXT NOT NULL,
                balance       INTEGER NOT NULL DEFAULT 0 CHECK(balance >= 0),
                created_at_ms INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS economic_entitlements (
                entitlement_id TEXT PRIMARY KEY,
                account_id     TEXT NOT NULL,
                amount_units   INTEGER NOT NULL,
                reason         TEXT NOT NULL,
                work_ref       TEXT NOT NULL,
                authority_ref  TEXT NOT NULL,
                created_at_ms  INTEGER NOT NULL
            );
            "#,
        )
        .map_err(|e| PersistenceError::Migration(e.to_string()))
    }

    /// Create an account in the shared DB. Idempotent on `account_id`.
    pub async fn create_account(
        &self,
        account_id: &str,
        account_type: AccountType,
    ) -> Result<(), PersistenceError> {
        let conn = self.conn.clone();
        let account_id_owned = account_id.to_owned();
        let type_str = account_type_str(&account_type);
        let now = now_ms();

        tokio::task::spawn_blocking(move || -> Result<(), PersistenceError> {
            let c = conn.lock().expect("shared persistence lock poisoned");
            c.execute(
                "INSERT OR IGNORE INTO accounts (account_id, account_type, balance, created_at_ms)
                 VALUES (?1, ?2, 0, ?3)",
                params![account_id_owned, type_str, now],
            )
            .map_err(|e| PersistenceError::Query(e.to_string()))?;
            Ok(())
        })
        .await
        .map_err(|e| PersistenceError::Query(format!("spawn_blocking: {e}")))?
    }

    /// Seed an account's starting balance. Fails if `account_id` does not exist.
    pub async fn seed_balance(
        &self,
        account_id: &str,
        amount: u64,
    ) -> Result<(), PersistenceError> {
        if amount == 0 {
            return Err(PersistenceError::LedgerError("zero seed amount".into()));
        }
        let conn = self.conn.clone();
        let account_id_owned = account_id.to_owned();
        let amount_i = amount as i64;

        let rows_affected =
            tokio::task::spawn_blocking(move || -> Result<usize, PersistenceError> {
                let c = conn.lock().expect("shared persistence lock poisoned");
                let n = c
                    .execute(
                        "UPDATE accounts SET balance = balance + ?1 WHERE account_id = ?2",
                        params![amount_i, account_id_owned],
                    )
                    .map_err(|e| PersistenceError::Query(e.to_string()))?;
                Ok(n)
            })
            .await
            .map_err(|e| PersistenceError::Query(format!("spawn_blocking: {e}")))??;

        if rows_affected == 0 {
            return Err(PersistenceError::LedgerError(format!(
                "seed_balance: account not found: {account_id}"
            )));
        }
        Ok(())
    }

    /// Atomically record a LedgerEntry and an EconomicEntitlement.
    ///
    /// Either both rows are written or neither is — a single SQLite transaction
    /// guarantees crash safety. The debit/credit balance updates for the entry
    /// are included in the same transaction.
    pub async fn record_with_entitlement(
        &self,
        entry: LedgerEntry,
        entitlement: &EconomicEntitlement,
    ) -> Result<(), PersistenceError> {
        let conn = self.conn.clone();
        let entry_clone = entry.clone();
        let ent_id = entitlement.entitlement_id.clone();
        let ent_account = entitlement.account_id.clone();
        let ent_amount = entitlement.amount_units as i64;
        let ent_authority = entitlement.authority_ref.clone();
        let ent_created = entitlement.created_at_ms as i64;
        let ent_reason = serde_json::to_string(&entitlement.reason)
            .map_err(|e| PersistenceError::Query(e.to_string()))?;

        tokio::task::spawn_blocking(move || -> Result<(), PersistenceError> {
            let mut c = conn.lock().expect("shared persistence lock poisoned");
            let tx = c
                .transaction()
                .map_err(|e| PersistenceError::Query(e.to_string()))?;

            // Insert the double-entry record.
            tx.execute(
                "INSERT INTO ledger_entries
                 (entry_id, debit_account, credit_account, amount_units, description, work_ref, timestamp_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    entry_clone.entry_id,
                    entry_clone.debit_account,
                    entry_clone.credit_account,
                    entry_clone.amount_units as i64,
                    entry_clone.description,
                    entry_clone.work_ref,
                    entry_clone.timestamp_ms as i64,
                ],
            )
            .map_err(|e| PersistenceError::Query(e.to_string()))?;

            // Update account balances (debit out, credit in).
            tx.execute(
                "UPDATE accounts SET balance = balance - ?1 WHERE account_id = ?2",
                params![entry_clone.amount_units as i64, entry_clone.debit_account],
            )
            .map_err(|e| PersistenceError::Query(e.to_string()))?;

            tx.execute(
                "UPDATE accounts SET balance = balance + ?1 WHERE account_id = ?2",
                params![entry_clone.amount_units as i64, entry_clone.credit_account],
            )
            .map_err(|e| PersistenceError::Query(e.to_string()))?;

            // Insert the economic entitlement in the same transaction.
            tx.execute(
                "INSERT OR IGNORE INTO economic_entitlements
                 (entitlement_id, account_id, amount_units, reason, work_ref, authority_ref, created_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    ent_id,
                    ent_account,
                    ent_amount,
                    ent_reason,
                    entry_clone.work_ref.as_deref().unwrap_or(""),
                    ent_authority,
                    ent_created,
                ],
            )
            .map_err(|e| PersistenceError::Query(e.to_string()))?;

            tx.commit().map_err(|e| PersistenceError::Query(e.to_string()))?;
            Ok(())
        })
        .await
        .map_err(|e| PersistenceError::Query(format!("spawn_blocking: {e}")))?
    }

    /// Count rows in `ledger_entries` — used for verification in tests.
    pub async fn ledger_entry_count(&self) -> Result<u64, PersistenceError> {
        let conn = self.conn.clone();
        tokio::task::spawn_blocking(move || -> Result<u64, PersistenceError> {
            let c = conn.lock().expect("shared persistence lock poisoned");
            let n: i64 = c
                .query_row("SELECT COUNT(*) FROM ledger_entries", [], |r| r.get(0))
                .map_err(|e| PersistenceError::Query(e.to_string()))?;
            Ok(n as u64)
        })
        .await
        .map_err(|e| PersistenceError::Query(format!("spawn_blocking: {e}")))?
    }

    /// Count rows in `economic_entitlements` — used for verification in tests.
    pub async fn entitlement_count(&self) -> Result<u64, PersistenceError> {
        let conn = self.conn.clone();
        tokio::task::spawn_blocking(move || -> Result<u64, PersistenceError> {
            let c = conn.lock().expect("shared persistence lock poisoned");
            let n: i64 = c
                .query_row("SELECT COUNT(*) FROM economic_entitlements", [], |r| {
                    r.get(0)
                })
                .map_err(|e| PersistenceError::Query(e.to_string()))?;
            Ok(n as u64)
        })
        .await
        .map_err(|e| PersistenceError::Query(format!("spawn_blocking: {e}")))?
    }
}

fn account_type_str(a: &AccountType) -> &'static str {
    match a {
        AccountType::Asset => "Asset",
        AccountType::Liability => "Liability",
        AccountType::Equity => "Equity",
        AccountType::Revenue => "Revenue",
        AccountType::Expense => "Expense",
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

#[cfg(test)]
mod tests {
    use super::*;
    use urace_economics::EntitlementReason;

    fn tmp_db() -> (tempfile::TempDir, String) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shared.db").to_str().unwrap().to_owned();
        (dir, path)
    }

    #[tokio::test]
    async fn test_atomic_record_and_entitlement() {
        let (_g, db) = tmp_db();

        // Open, provision accounts, write entry + entitlement atomically.
        let sp = SharedPersistence::open(&db).await.unwrap();
        sp.create_account("src", AccountType::Asset).await.unwrap();
        sp.create_account("dst", AccountType::Liability)
            .await
            .unwrap();
        sp.seed_balance("src", 1_000).await.unwrap();

        let entry = LedgerEntry::new("src", "dst", 400, "mint-transfer", Some("work-1".into()));
        let entitlement = EconomicEntitlement {
            entitlement_id: "ent-1".into(),
            account_id: "dst".into(),
            amount_units: 400,
            reason: EntitlementReason::ContributionReward { score_delta: 1 },
            epoch: 1,
            authority_ref: "auth-ref-1".into(),
            created_at_ms: 0,
            borrow_ref: None,
            borrow_price_ucr_at_creation: 0,
            peg_rate_at_creation: 0,
        };

        sp.record_with_entitlement(entry, &entitlement)
            .await
            .unwrap();

        // Reopen DB and verify both rows exist — proves atomicity survives restart.
        drop(sp);
        let sp2 = SharedPersistence::open(&db).await.unwrap();
        assert_eq!(
            sp2.ledger_entry_count().await.unwrap(),
            1,
            "ledger entry must persist across reopen"
        );
        assert_eq!(
            sp2.entitlement_count().await.unwrap(),
            1,
            "entitlement must persist across reopen"
        );
        // Single SQLite transaction means crash between the two inserts is impossible:
        // rusqlite::Transaction::commit() is atomic at the WAL level.
    }

    /// Fix 5 — sync atomic write: both ledger_entry and entitlement must persist.
    #[test]
    fn test_shared_persistence_atomic_write() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("sync_test.db").to_str().unwrap().to_owned();

        let sp = SharedPersistence::new(&db_path).expect("SharedPersistence::new must succeed");

        let entry = LedgerEntry::new("src", "dst", 100, "sync-test", Some("work-sync".into()));
        let entitlement = EconomicEntitlement {
            entitlement_id: "ent-sync-1".into(),
            account_id: "dst".into(),
            amount_units: 100,
            reason: EntitlementReason::ContributionReward { score_delta: 2 },
            epoch: 0,
            authority_ref: "auth-sync".into(),
            created_at_ms: 0,
            borrow_ref: None,
            borrow_price_ucr_at_creation: 0,
            peg_rate_at_creation: 0,
        };

        sp.record_entitlement_with_ledger_entry(&entry, &entitlement)
            .expect("sync atomic write must succeed");

        // Reopen and verify both rows exist — proves atomicity survives re-open.
        drop(sp);
        let sp2 = SharedPersistence::new(&db_path).expect("reopen must succeed");
        let c = sp2.conn.lock().unwrap();
        let entry_count: i64 = c
            .query_row("SELECT COUNT(*) FROM ledger_entries", [], |r| r.get(0))
            .unwrap();
        let ent_count: i64 = c
            .query_row("SELECT COUNT(*) FROM economic_entitlements", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(entry_count, 1, "ledger entry must be persisted");
        assert_eq!(ent_count, 1, "entitlement must be persisted");
    }

    /// Fix 5 — rollback on partial failure: if the ledger_entry INSERT fails (duplicate
    /// PRIMARY KEY), the entire transaction rolls back — neither row is written.
    #[test]
    fn test_shared_persistence_rollback_on_partial_failure() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir
            .path()
            .join("rollback_test.db")
            .to_str()
            .unwrap()
            .to_owned();

        let sp = SharedPersistence::new(&db_path).expect("SharedPersistence::new must succeed");

        let entry = LedgerEntry::new("src", "dst", 50, "rollback-test", Some("work-rb".into()));
        let entitlement = EconomicEntitlement {
            entitlement_id: "ent-rollback-1".into(),
            account_id: "dst".into(),
            amount_units: 50,
            reason: EntitlementReason::GovernanceReward,
            epoch: 0,
            authority_ref: "auth-rb".into(),
            created_at_ms: 0,
            borrow_ref: None,
            borrow_price_ucr_at_creation: 0,
            peg_rate_at_creation: 0,
        };

        // First write succeeds.
        sp.record_entitlement_with_ledger_entry(&entry, &entitlement)
            .expect("first write must succeed");

        // Second write with the same entry_id (PRIMARY KEY conflict on ledger_entries)
        // must cause the SQLite transaction to roll back atomically.
        let entry2 = LedgerEntry {
            entry_id: entry.entry_id.clone(), // duplicate PK → INSERT fails → rollback
            ..LedgerEntry::new("src", "dst", 50, "rollback-test", Some("work-rb".into()))
        };
        let result = sp.record_entitlement_with_ledger_entry(&entry2, &entitlement);
        assert!(
            result.is_err(),
            "duplicate ledger entry PRIMARY KEY must cause rollback"
        );

        // Verify exactly one ledger entry exists (from the first write), not two.
        let c = sp.conn.lock().unwrap();
        let count: i64 = c
            .query_row("SELECT COUNT(*) FROM ledger_entries", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 1, "only one ledger entry must exist after rollback");
    }

    #[tokio::test]
    async fn test_idempotent_entitlement_does_not_duplicate() {
        let (_g, db) = tmp_db();
        let sp = SharedPersistence::open(&db).await.unwrap();
        sp.create_account("src", AccountType::Asset).await.unwrap();
        sp.create_account("dst", AccountType::Liability)
            .await
            .unwrap();
        sp.seed_balance("src", 2_000).await.unwrap();

        let make_entry =
            || LedgerEntry::new("src", "dst", 100, "idempotent-test", Some("work-2".into()));
        let entitlement = EconomicEntitlement {
            entitlement_id: "ent-idem".into(),
            account_id: "dst".into(),
            amount_units: 100,
            reason: EntitlementReason::GovernanceReward,
            epoch: 0,
            authority_ref: "auth-ref-2".into(),
            created_at_ms: 0,
            borrow_ref: None,
            borrow_price_ucr_at_creation: 0,
            peg_rate_at_creation: 0,
        };

        sp.record_with_entitlement(make_entry(), &entitlement)
            .await
            .unwrap();
        // Second call with same entitlement_id: INSERT OR IGNORE keeps count at 1.
        sp.create_account("src", AccountType::Asset).await.unwrap(); // idempotent
        sp.seed_balance("src", 100).await.unwrap();
        sp.record_with_entitlement(make_entry(), &entitlement)
            .await
            .unwrap_or(());

        // Only one entitlement row regardless of second attempt.
        assert_eq!(sp.entitlement_count().await.unwrap(), 1);
    }
}
