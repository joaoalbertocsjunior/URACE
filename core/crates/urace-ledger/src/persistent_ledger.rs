//! SQLite-backed persistent ledger wrapping `urace_economics::DoubleEntryLedger`.
//!
//! Write-through: every `record()` writes the entry and balance deltas to
//! SQLite in a single transaction, then applies the move to the in-memory
//! ledger. On startup, `open()` seeds balances from the persisted `accounts`
//! table — the DB column is authoritative so cold recovery is a direct read
//! without replay.
//!
//! The SQLite backend is `rusqlite` (shared with `ldk-node`'s copy of
//! `libsqlite3-sys` — using `sqlx 0.8` would pull in `libsqlite3-sys 0.28`
//! and conflict at the native-link layer with `ldk-node`'s `0.25`). Async is
//! provided by `tokio::task::spawn_blocking` at the call site, preserving the
//! `async fn` surface area called for in the task spec.

use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use std::sync::{Arc, Mutex};

use urace_economics::double_entry::{Account, AccountType, DoubleEntryLedger, LedgerEntry};

/// SQLite-backed persistent ledger.
///
/// The connection is wrapped in a `Mutex` — SQLite handles a single writer
/// at a time, and all mutations go through `spawn_blocking`, so lock
/// contention is bounded by the ledger's own write cadence.
pub struct PersistentLedger {
    conn: Arc<Mutex<Connection>>,
    memory: DoubleEntryLedger,
}

impl PersistentLedger {
    /// Open (or create) a SQLite database at `db_path`, run the embedded
    /// schema migrations, and rehydrate the in-memory ledger from existing
    /// rows.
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

        let ledger = Self {
            conn: Arc::new(Mutex::new(conn)),
            memory: DoubleEntryLedger::new(),
        };
        ledger.load_from_db().await?;
        Ok(ledger)
    }

    fn migrate(conn: &Connection) -> Result<(), PersistenceError> {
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
            "#,
        )
        .map_err(|e| PersistenceError::Migration(e.to_string()))?;
        Ok(())
    }

    async fn load_from_db(&self) -> Result<(), PersistenceError> {
        let conn = self.conn.clone();
        let rows = tokio::task::spawn_blocking(
            move || -> Result<Vec<(String, String, i64)>, PersistenceError> {
                let c = conn.lock().expect("ledger connection lock poisoned");
                let mut stmt = c
                    .prepare("SELECT account_id, account_type, balance FROM accounts")
                    .map_err(|e| PersistenceError::Query(e.to_string()))?;
                let mut acc = Vec::new();
                let mapped = stmt
                    .query_map([], |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, i64>(2)?,
                        ))
                    })
                    .map_err(|e| PersistenceError::Query(e.to_string()))?;
                for row in mapped {
                    acc.push(row.map_err(|e| PersistenceError::Query(e.to_string()))?);
                }
                Ok(acc)
            },
        )
        .await
        .map_err(|e| PersistenceError::Query(format!("spawn_blocking: {e}")))??;

        for (account_id, type_str, balance_i) in rows {
            let account_type = parse_account_type(&type_str);
            self.memory.create_account(&account_id, account_type);
            if balance_i > 0 {
                self.memory
                    .seed_balance(&account_id, balance_i as u64)
                    .map_err(|e| PersistenceError::LedgerError(format!("{e:?}")))?;
            }
        }
        Ok(())
    }

    /// Create an account and persist it. Idempotent on `account_id`.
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
            let c = conn.lock().expect("ledger connection lock poisoned");
            c.execute(
                "INSERT OR IGNORE INTO accounts (account_id, account_type, balance, created_at_ms)
                 VALUES (?1, ?2, 0, ?3)",
                params![account_id_owned, type_str, now],
            )
            .map_err(|e| PersistenceError::Query(e.to_string()))?;
            Ok(())
        })
        .await
        .map_err(|e| PersistenceError::Query(format!("spawn_blocking: {e}")))??;

        self.memory.create_account(account_id, account_type);
        Ok(())
    }

    /// Seed an account's balance from an external funding source — persists
    /// the balance delta and updates in-memory state inside the same logical
    /// transaction.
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

        let rows_affected = tokio::task::spawn_blocking(move || -> Result<usize, PersistenceError> {
            let c = conn.lock().expect("ledger connection lock poisoned");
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
        self.memory
            .seed_balance(account_id, amount)
            .map_err(|e| PersistenceError::LedgerError(format!("{e:?}")))?;
        Ok(())
    }

    /// Record a double-entry transaction atomically.
    ///
    /// The in-memory ledger validates first (zero amount, missing account,
    /// insufficient balance). On success the entry row and balance deltas are
    /// written to SQLite in a single transaction.
    pub async fn record(&self, entry: LedgerEntry) -> Result<(), PersistenceError> {
        // Validate against in-memory invariants. On failure, nothing is
        // written to the DB.
        self.memory
            .record(entry.clone())
            .map_err(|e| PersistenceError::LedgerError(format!("{e:?}")))?;

        let conn = self.conn.clone();
        let entry_clone = entry.clone();
        tokio::task::spawn_blocking(move || -> Result<(), PersistenceError> {
            let mut c = conn.lock().expect("ledger connection lock poisoned");
            let tx = c
                .transaction()
                .map_err(|e| PersistenceError::Query(e.to_string()))?;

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

            tx.commit().map_err(|e| PersistenceError::Query(e.to_string()))?;
            Ok(())
        })
        .await
        .map_err(|e| PersistenceError::Query(format!("spawn_blocking: {e}")))??;

        Ok(())
    }

    /// Current balance for `account_id` — from in-memory state.
    pub fn balance(&self, account_id: &str) -> Option<u64> {
        self.memory.balance(account_id)
    }

    /// Double-entry invariant check (total debits == total credits).
    pub fn verify_balance_invariant(&self) -> bool {
        self.memory.verify_balance_invariant()
    }

    /// Fetch all persisted accounts straight from the DB — useful for audit
    /// and post-recovery reconciliation.
    pub async fn all_accounts(&self) -> Result<Vec<Account>, PersistenceError> {
        let conn = self.conn.clone();
        tokio::task::spawn_blocking(move || -> Result<Vec<Account>, PersistenceError> {
            let c = conn.lock().expect("ledger connection lock poisoned");
            let mut stmt = c
                .prepare("SELECT account_id, account_type, balance, created_at_ms FROM accounts")
                .map_err(|e| PersistenceError::Query(e.to_string()))?;
            let rows = stmt
                .query_map([], |r| {
                    Ok(Account {
                        account_id: r.get::<_, String>(0)?,
                        account_type: parse_account_type(&r.get::<_, String>(1)?),
                        balance: r.get::<_, i64>(2)? as u64,
                        created_at_ms: r.get::<_, i64>(3)? as u64,
                    })
                })
                .map_err(|e| PersistenceError::Query(e.to_string()))?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row.map_err(|e| PersistenceError::Query(e.to_string()))?);
            }
            Ok(out)
        })
        .await
        .map_err(|e| PersistenceError::Query(format!("spawn_blocking: {e}")))?
    }

    /// Fetch a single persisted account by id — returns `None` if missing.
    pub async fn get_account(
        &self,
        account_id: &str,
    ) -> Result<Option<Account>, PersistenceError> {
        let conn = self.conn.clone();
        let account_id_owned = account_id.to_owned();
        tokio::task::spawn_blocking(move || -> Result<Option<Account>, PersistenceError> {
            let c = conn.lock().expect("ledger connection lock poisoned");
            c.query_row(
                "SELECT account_id, account_type, balance, created_at_ms
                 FROM accounts WHERE account_id = ?1",
                params![account_id_owned],
                |r| {
                    Ok(Account {
                        account_id: r.get::<_, String>(0)?,
                        account_type: parse_account_type(&r.get::<_, String>(1)?),
                        balance: r.get::<_, i64>(2)? as u64,
                        created_at_ms: r.get::<_, i64>(3)? as u64,
                    })
                },
            )
            .optional()
            .map_err(|e| PersistenceError::Query(e.to_string()))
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

fn parse_account_type(s: &str) -> AccountType {
    match s {
        "Asset" => AccountType::Asset,
        "Liability" => AccountType::Liability,
        "Equity" => AccountType::Equity,
        "Revenue" => AccountType::Revenue,
        _ => AccountType::Expense,
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

/// Errors surfaced by the persistent ledger.
#[derive(Debug)]
pub enum PersistenceError {
    Connection(String),
    Migration(String),
    Query(String),
    LedgerError(String),
}

impl std::fmt::Display for PersistenceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Connection(s) => write!(f, "persistence connection error: {s}"),
            Self::Migration(s) => write!(f, "persistence migration error: {s}"),
            Self::Query(s) => write!(f, "persistence query error: {s}"),
            Self::LedgerError(s) => write!(f, "ledger error: {s}"),
        }
    }
}

impl std::error::Error for PersistenceError {}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_db() -> (tempfile::TempDir, String) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir
            .path()
            .join("ledger.db")
            .to_str()
            .unwrap()
            .to_owned();
        (dir, path)
    }

    #[tokio::test]
    async fn test_open_and_create_account() {
        let (_g, db) = tmp_db();
        let ledger = PersistentLedger::open(&db).await.unwrap();
        ledger
            .create_account("alice", AccountType::Asset)
            .await
            .unwrap();
        let accounts = ledger.all_accounts().await.unwrap();
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].account_id, "alice");
    }

    #[tokio::test]
    async fn test_record_persists_entry_and_updates_balance() {
        let (_g, db) = tmp_db();
        let ledger = PersistentLedger::open(&db).await.unwrap();
        ledger
            .create_account("source", AccountType::Asset)
            .await
            .unwrap();
        ledger
            .create_account("sink", AccountType::Liability)
            .await
            .unwrap();
        ledger.seed_balance("source", 1_000).await.unwrap();

        let entry = LedgerEntry::new("source", "sink", 400, "test transfer", None);
        ledger.record(entry).await.unwrap();

        assert_eq!(ledger.balance("source"), Some(600));
        assert_eq!(ledger.balance("sink"), Some(400));
        assert!(ledger.verify_balance_invariant());
    }

    #[tokio::test]
    async fn test_crash_recovery_restores_balances() {
        let (guard, db) = tmp_db();
        {
            let ledger = PersistentLedger::open(&db).await.unwrap();
            ledger
                .create_account("acc1", AccountType::Asset)
                .await
                .unwrap();
            ledger
                .create_account("acc2", AccountType::Liability)
                .await
                .unwrap();
            ledger.seed_balance("acc1", 500).await.unwrap();
            let e = LedgerEntry::new("acc1", "acc2", 200, "pre-crash", None);
            ledger.record(e).await.unwrap();
            assert_eq!(ledger.balance("acc1"), Some(300));
        }
        // Simulate restart — reopen the same file.
        let reopened = PersistentLedger::open(&db).await.unwrap();
        assert_eq!(reopened.balance("acc1"), Some(300));
        assert_eq!(reopened.balance("acc2"), Some(200));
        assert!(reopened.verify_balance_invariant());
        drop(guard);
    }

    #[tokio::test]
    async fn test_zero_amount_rejected_before_write() {
        let (_g, db) = tmp_db();
        let ledger = PersistentLedger::open(&db).await.unwrap();
        ledger
            .create_account("src", AccountType::Asset)
            .await
            .unwrap();
        ledger
            .create_account("dst", AccountType::Liability)
            .await
            .unwrap();
        ledger.seed_balance("src", 100).await.unwrap();
        let entry = LedgerEntry::new("src", "dst", 0, "zero", None);
        assert!(ledger.record(entry).await.is_err());
    }

    #[tokio::test]
    async fn test_get_account_roundtrip() {
        let (_g, db) = tmp_db();
        let ledger = PersistentLedger::open(&db).await.unwrap();
        ledger
            .create_account("acc", AccountType::Revenue)
            .await
            .unwrap();
        ledger.seed_balance("acc", 42).await.unwrap();
        let fetched = ledger.get_account("acc").await.unwrap().unwrap();
        assert_eq!(fetched.balance, 42);
        assert_eq!(fetched.account_type, AccountType::Revenue);
        assert!(ledger.get_account("ghost").await.unwrap().is_none());
    }
}
