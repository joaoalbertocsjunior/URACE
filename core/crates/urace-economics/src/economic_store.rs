//! SQLite-backed store for economic entitlements, contribution claims, and
//! settlement instructions.
//!
//! Uses `rusqlite` (shared with the ledger's persistence backend — avoids the
//! `libsqlite3-sys` native-link conflict `sqlx 0.8` would introduce). Async
//! is provided by `tokio::task::spawn_blocking` at the call site.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::duties::{ClaimStatus, ContributionClaim};
use crate::settlement_instruction::{
    SettlementInstruction, SettlementRail, SettlementStatus,
};
use crate::{EconomicEntitlement, EntitlementReason};
use urace_types::EconomyScope;

/// Point-in-time snapshot of a settlement rail's pool balance.
///
/// Written after every pool rebalance or oracle-verified backing check.
/// Full epoch-indexed query support and table migration are part of PR-G.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PoolBalanceSnapshot {
    pub epoch: u64,
    pub rail: String,
    pub balance_units: u64,
    pub recorded_at: u64,
}

/// SQLite-backed store for ledger-adjacent economic records.
pub struct EconomicStore {
    conn: Arc<Mutex<Connection>>,
}

impl EconomicStore {
    /// Open (or create) a SQLite database at `db_path` and create tables.
    pub async fn open(db_path: &str) -> Result<Self, StoreError> {
        let path_owned = db_path.to_owned();
        let conn = tokio::task::spawn_blocking(move || -> Result<Connection, StoreError> {
            if let Some(parent) = Path::new(&path_owned).parent() {
                if !parent.as_os_str().is_empty() {
                    let _ = std::fs::create_dir_all(parent);
                }
            }
            let c = Connection::open(&path_owned)
                .map_err(|e| StoreError::Connection(e.to_string()))?;
            let _ = c.pragma_update(None, "journal_mode", "WAL");
            c.execute_batch(
                r#"
                CREATE TABLE IF NOT EXISTS economic_entitlements (
                    entitlement_id TEXT PRIMARY KEY,
                    account_id     TEXT NOT NULL,
                    amount_units   INTEGER NOT NULL,
                    reason         TEXT NOT NULL,
                    work_ref       TEXT NOT NULL,
                    authority_ref  TEXT NOT NULL,
                    created_at_ms  INTEGER NOT NULL
                );
                CREATE TABLE IF NOT EXISTS contribution_claims (
                    claim_id          TEXT PRIMARY KEY,
                    contributor_id    TEXT NOT NULL,
                    work_ref          TEXT NOT NULL,
                    artifact_digest   TEXT NOT NULL,
                    status            TEXT NOT NULL,
                    submitted_at_ms   INTEGER NOT NULL,
                    verifier_id       TEXT,
                    attributed_amount INTEGER,
                    economy_scope     TEXT NOT NULL DEFAULT 'required'
                );
                CREATE TABLE IF NOT EXISTS settlement_instructions (
                    instruction_id    TEXT PRIMARY KEY,
                    entitlement_id    TEXT NOT NULL,
                    recipient_address TEXT NOT NULL,
                    amount_units      INTEGER NOT NULL,
                    rail              TEXT NOT NULL,
                    idempotency_key   TEXT NOT NULL UNIQUE,
                    status            TEXT NOT NULL DEFAULT 'Pending',
                    created_at_ms     INTEGER NOT NULL
                );
                CREATE TABLE IF NOT EXISTS pool_balance_snapshots (
                    epoch        INTEGER NOT NULL,
                    rail         TEXT NOT NULL,
                    balance_units INTEGER NOT NULL,
                    recorded_at  INTEGER NOT NULL,
                    PRIMARY KEY (epoch, rail)
                );
                "#,
            )
            .map_err(|e| StoreError::Query(e.to_string()))?;
            // Idempotent column migration: tolerate "duplicate column" on
            // already-migrated DBs. SQLite has no ADD COLUMN IF NOT EXISTS.
            let _ = c.execute(
                "ALTER TABLE contribution_claims ADD COLUMN economy_scope TEXT NOT NULL DEFAULT 'required'",
                [],
            );
            Ok(c)
        })
        .await
        .map_err(|e| StoreError::Connection(format!("spawn_blocking: {e}")))??;

        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    /// Persist an entitlement. Idempotent on `entitlement_id`.
    pub async fn save_entitlement(
        &self,
        e: &EconomicEntitlement,
    ) -> Result<(), StoreError> {
        let reason_json = serde_json::to_string(&e.reason)
            .map_err(|err| StoreError::Query(err.to_string()))?;
        let conn = self.conn.clone();
        let id = e.entitlement_id.clone();
        let account = e.account_id.clone();
        let amount = e.amount_units as i64;
        let authority = e.authority_ref.clone();
        let created = e.created_at_ms as i64;

        tokio::task::spawn_blocking(move || -> Result<(), StoreError> {
            let c = conn.lock().expect("store connection lock poisoned");
            c.execute(
                "INSERT OR IGNORE INTO economic_entitlements
                 (entitlement_id, account_id, amount_units, reason, work_ref, authority_ref, created_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![id, account, amount, reason_json, "", authority, created],
            )
            .map_err(|err| StoreError::Query(err.to_string()))?;
            Ok(())
        })
        .await
        .map_err(|e| StoreError::Query(format!("spawn_blocking: {e}")))?
    }

    /// Load all entitlements for an account.
    pub async fn entitlements_for(
        &self,
        account_id: &str,
    ) -> Result<Vec<EconomicEntitlement>, StoreError> {
        let conn = self.conn.clone();
        let account_owned = account_id.to_owned();

        tokio::task::spawn_blocking(
            move || -> Result<Vec<EconomicEntitlement>, StoreError> {
                let c = conn.lock().expect("store connection lock poisoned");
                let mut stmt = c
                    .prepare(
                        "SELECT entitlement_id, account_id, amount_units, reason, authority_ref, created_at_ms
                         FROM economic_entitlements WHERE account_id = ?1",
                    )
                    .map_err(|e| StoreError::Query(e.to_string()))?;
                let rows = stmt
                    .query_map(params![account_owned], |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, i64>(2)?,
                            r.get::<_, String>(3)?,
                            r.get::<_, String>(4)?,
                            r.get::<_, i64>(5)?,
                        ))
                    })
                    .map_err(|e| StoreError::Query(e.to_string()))?;
                let mut out = Vec::new();
                for row in rows {
                    let (entitlement_id, account_id_val, amount_i, reason_json, authority_ref, created_at_ms) =
                        row.map_err(|e| StoreError::Query(e.to_string()))?;
                    let reason: EntitlementReason = serde_json::from_str(&reason_json)
                        .map_err(|e| StoreError::Query(e.to_string()))?;
                    out.push(EconomicEntitlement {
                        entitlement_id,
                        account_id: account_id_val,
                        amount_units: amount_i as u64,
                        reason,
                        epoch: 0,
                        authority_ref,
                        created_at_ms: created_at_ms as u64,
                        borrow_ref: None,
                        borrow_price_ucr_at_creation: 0,
                        peg_rate_at_creation: 0,
                    });
                }
                Ok(out)
            },
        )
        .await
        .map_err(|e| StoreError::Query(format!("spawn_blocking: {e}")))?
    }

    /// Persist a contribution claim. Upserts on `claim_id` (claim lifecycle
    /// updates in place).
    pub async fn save_claim(&self, c: &ContributionClaim) -> Result<(), StoreError> {
        let conn = self.conn.clone();
        let claim_id = c.claim_id.clone();
        let contributor_id = c.contributor_id.clone();
        let work_ref = c.work_ref.clone();
        let artifact_digest = c.artifact_digest.clone();
        let status = claim_status_str(&c.status).to_owned();
        let submitted = c.submitted_at_ms as i64;
        let verifier_id = c.verifier_id.clone();
        let attributed = c.attributed_amount.map(|v| v as i64);
        let scope = c.economy_scope.tag().to_owned();

        tokio::task::spawn_blocking(move || -> Result<(), StoreError> {
            let c = conn.lock().expect("store connection lock poisoned");
            c.execute(
                "INSERT OR REPLACE INTO contribution_claims
                 (claim_id, contributor_id, work_ref, artifact_digest, status, submitted_at_ms, verifier_id, attributed_amount, economy_scope)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![claim_id, contributor_id, work_ref, artifact_digest, status, submitted, verifier_id, attributed, scope],
            )
            .map_err(|e| StoreError::Query(e.to_string()))?;
            Ok(())
        })
        .await
        .map_err(|e| StoreError::Query(format!("spawn_blocking: {e}")))?
    }

    /// Load a claim by id.
    pub async fn get_claim(
        &self,
        claim_id: &str,
    ) -> Result<Option<ContributionClaim>, StoreError> {
        let conn = self.conn.clone();
        let claim_id_owned = claim_id.to_owned();
        tokio::task::spawn_blocking(move || -> Result<Option<ContributionClaim>, StoreError> {
            let c = conn.lock().expect("store connection lock poisoned");
            c.query_row(
                "SELECT claim_id, contributor_id, work_ref, artifact_digest, status, submitted_at_ms, verifier_id, attributed_amount, economy_scope
                 FROM contribution_claims WHERE claim_id = ?1",
                params![claim_id_owned],
                |r| {
                    let status_s: String = r.get(4)?;
                    let scope_s: String = r.get(8)?;
                    Ok(ContributionClaim {
                        claim_id: r.get(0)?,
                        contributor_id: r.get(1)?,
                        work_ref: r.get(2)?,
                        artifact_digest: r.get(3)?,
                        status: parse_claim_status(&status_s),
                        submitted_at_ms: r.get::<_, i64>(5)? as u64,
                        verifier_id: r.get(6)?,
                        attributed_amount: r.get::<_, Option<i64>>(7)?.map(|v| v as u64),
                        economy_scope: parse_economy_scope(&scope_s),
                    })
                },
            )
            .optional()
            .map_err(|e| StoreError::Query(e.to_string()))
        })
        .await
        .map_err(|e| StoreError::Query(format!("spawn_blocking: {e}")))?
    }

    /// Save a settlement instruction. The `idempotency_key` UNIQUE constraint
    /// prevents duplicate rail submissions.
    pub async fn save_instruction(
        &self,
        instr: &SettlementInstruction,
    ) -> Result<(), StoreError> {
        let conn = self.conn.clone();
        let instruction_id = instr.instruction_id.clone();
        let entitlement_id = instr.entitlement_id.clone();
        let recipient = instr.recipient_address.clone();
        let amount = instr.amount_units as i64;
        let rail = rail_str(&instr.rail).to_owned();
        let idem = instr.idempotency_key.clone();
        let status = status_str(&instr.status);
        let created = instr.created_at_ms as i64;

        tokio::task::spawn_blocking(move || -> Result<(), StoreError> {
            let c = conn.lock().expect("store connection lock poisoned");
            c.execute(
                "INSERT OR IGNORE INTO settlement_instructions
                 (instruction_id, entitlement_id, recipient_address, amount_units, rail, idempotency_key, status, created_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![instruction_id, entitlement_id, recipient, amount, rail, idem, status, created],
            )
            .map_err(|e| StoreError::Query(e.to_string()))?;
            Ok(())
        })
        .await
        .map_err(|e| StoreError::Query(format!("spawn_blocking: {e}")))?
    }

    /// Count persisted instructions — used in audits and recovery checks.
    pub async fn instruction_count(&self) -> Result<u64, StoreError> {
        let conn = self.conn.clone();
        tokio::task::spawn_blocking(move || -> Result<u64, StoreError> {
            let c = conn.lock().expect("store connection lock poisoned");
            let n: i64 = c
                .query_row(
                    "SELECT COUNT(*) FROM settlement_instructions",
                    [],
                    |r| r.get(0),
                )
                .map_err(|e| StoreError::Query(e.to_string()))?;
            Ok(n as u64)
        })
        .await
        .map_err(|e| StoreError::Query(format!("spawn_blocking: {e}")))?
    }
}

fn claim_status_str(s: &ClaimStatus) -> &'static str {
    match s {
        ClaimStatus::Submitted => "Submitted",
        ClaimStatus::UnderReview => "UnderReview",
        ClaimStatus::Verified => "Verified",
        ClaimStatus::Rejected => "Rejected",
        ClaimStatus::Attributed => "Attributed",
    }
}

fn parse_claim_status(s: &str) -> ClaimStatus {
    match s {
        "UnderReview" => ClaimStatus::UnderReview,
        "Verified" => ClaimStatus::Verified,
        "Rejected" => ClaimStatus::Rejected,
        "Attributed" => ClaimStatus::Attributed,
        _ => ClaimStatus::Submitted,
    }
}

/// Parse SQLite-persisted `economy_scope` tag. Unknown or legacy NULL rows
/// default to `Required` (matches column default and serde default).
fn parse_economy_scope(s: &str) -> EconomyScope {
    match s {
        "meta_only" => EconomyScope::MetaOnly,
        _ => EconomyScope::Required,
    }
}

fn rail_str(r: &SettlementRail) -> &'static str {
    match r {
        SettlementRail::Lightning => "Lightning",
        SettlementRail::Evm => "Evm",
        SettlementRail::Bank => "Bank",
        SettlementRail::Internal => "Internal",
    }
}

fn status_str(s: &SettlementStatus) -> String {
    match s {
        SettlementStatus::Pending => "Pending".into(),
        SettlementStatus::Submitted => "Submitted".into(),
        SettlementStatus::Confirmed => "Confirmed".into(),
        SettlementStatus::Failed(msg) => format!("Failed:{msg}"),
    }
}

/// Errors surfaced by the economic store.
#[derive(Debug)]
pub enum StoreError {
    Connection(String),
    Query(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Connection(s) => write!(f, "store connection error: {s}"),
            Self::Query(s) => write!(f, "store query error: {s}"),
        }
    }
}

impl std::error::Error for StoreError {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settlement_instruction::{SettlementInstruction, SettlementRail};
    use crate::EntitlementReason;

    fn tmp_db() -> (tempfile::TempDir, String) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("econ.db").to_str().unwrap().to_owned();
        (dir, path)
    }

    #[tokio::test]
    async fn test_open_creates_tables() {
        let (_g, db) = tmp_db();
        let _store = EconomicStore::open(&db).await.unwrap();
    }

    #[tokio::test]
    async fn test_save_and_load_entitlement() {
        let (_g, db) = tmp_db();
        let store = EconomicStore::open(&db).await.unwrap();
        let ent = EconomicEntitlement::new(
            "alice",
            100,
            EntitlementReason::ContributionReward { score_delta: 5 },
            1,
            "authority-xyz",
        );
        store.save_entitlement(&ent).await.unwrap();
        let loaded = store.entitlements_for("alice").await.unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].amount_units, 100);
        assert_eq!(loaded[0].authority_ref, "authority-xyz");
    }

    #[tokio::test]
    async fn test_save_entitlement_idempotent() {
        let (_g, db) = tmp_db();
        let store = EconomicStore::open(&db).await.unwrap();
        let ent = EconomicEntitlement::new(
            "bob",
            50,
            EntitlementReason::GovernanceReward,
            0,
            "gov-1",
        );
        store.save_entitlement(&ent).await.unwrap();
        store.save_entitlement(&ent).await.unwrap();
        let loaded = store.entitlements_for("bob").await.unwrap();
        assert_eq!(loaded.len(), 1);
    }

    #[tokio::test]
    async fn test_save_instruction_idempotency_unique() {
        let (_g, db) = tmp_db();
        let store = EconomicStore::open(&db).await.unwrap();
        let instr = SettlementInstruction::new(
            "ent-1",
            "fund-1",
            200,
            "recipient-address",
            SettlementRail::Internal,
        );
        store.save_instruction(&instr).await.unwrap();
        store.save_instruction(&instr).await.unwrap();
        assert_eq!(store.instruction_count().await.unwrap(), 1);
    }

    #[tokio::test]
    async fn test_claim_upsert_roundtrip() {
        let (_g, db) = tmp_db();
        let store = EconomicStore::open(&db).await.unwrap();
        let mut claim = ContributionClaim::submit("alice", "work-1", "sha256:abc", None).unwrap();
        store.save_claim(&claim).await.unwrap();
        claim.verify("bob").unwrap();
        store.save_claim(&claim).await.unwrap(); // upsert
        let loaded = store.get_claim(&claim.claim_id).await.unwrap().unwrap();
        assert_eq!(loaded.status, ClaimStatus::Verified);
        assert_eq!(loaded.verifier_id.as_deref(), Some("bob"));
    }
}
