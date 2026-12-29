//! Ledger schema versioning.
//!
//! Rust port of the `LEDGER_SCHEMA_VERSION` / `can_read_schema` logic from
//! `signed_ledger.py`, plus a `validate_row_schema` helper for use when
//! reading individual journal rows.
//!
//! The Python file treated `schema_version` as an opaque string
//! (`"urace-signed-block-v1"`); for the Rust port we normalise it to a
//! monotonically increasing `u32` to enable forward-compatibility checks:
//! a row is readable if `row_version <= current_version`.

use serde_json::Value;
use thiserror::Error;

/// The schema version written into every new journal row.
///
/// Bump this when the row format changes in a backward-incompatible way.
/// Rows with `schema_version <= CURRENT_SCHEMA_VERSION` can always be read.
///
/// ## v2 (this release — PR-G coordinated migration)
/// - `payment_proof_id: Option<String>` added to borrow rows (PR-A).
///   Historical rows missing the field default to `null` via `#[serde(default)]`.
/// - `peg_rate` / `peg_rate_snapshot` added to settlement rows (PR-F).
///   Historical rows missing the field default to `0` (pre-peg legacy; peg unknown).
/// - `pool_backing_oracle_id: Option<String>` added to settlement rows (PR-B).
///   Historical rows missing the field default to `null` via `#[serde(default)]`.
/// - `Deprecate` and `EquityRelease` journal event kinds added (PR-D) — already enum variants.
///   Unknown event kinds in historical rows are treated as opaque `Raw` payloads; not rejected.
pub const CURRENT_SCHEMA_VERSION: u32 = 2;

/// Errors raised when a journal row's schema cannot be validated.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum SchemaVersionError {
    #[error("missing schema_version field")]
    Missing,
    #[error("unsupported schema version {found} (current: {current})")]
    Unsupported { found: u32, current: u32 },
}

// ── Public API ────────────────────────────────────────────────────────────────

/// Return `true` if this runtime can interpret a row that was written with
/// `row_version`.
///
/// A row is readable as long as it was written with a version ≤ the current
/// runtime's schema version (forward compatibility — newer rows require a
/// runtime upgrade).
///
/// ```
/// # use urace_ledger::schema_version::{can_read_schema, CURRENT_SCHEMA_VERSION};
/// assert!(can_read_schema(1, CURRENT_SCHEMA_VERSION));
/// assert!(can_read_schema(0, CURRENT_SCHEMA_VERSION));
/// assert!(!can_read_schema(CURRENT_SCHEMA_VERSION + 1, CURRENT_SCHEMA_VERSION));
/// ```
pub fn can_read_schema(row_version: u32, current_version: u32) -> bool {
    row_version <= current_version
}

/// Migrate a single JSONL row from `from_version` to `to_version` by adding
/// any fields that were absent in the older format with their default values.
///
/// Supported migrations:
/// - v0 → v1: adds `"cost_type": "Overhead"` when missing.
/// - v1 → v2:
///   - Borrow rows missing `payment_proof_id`: adds `"payment_proof_id": null`.
///   - Settlement rows missing `peg_rate`: adds `"peg_rate": 0` (pre-peg legacy).
///   - Settlement rows missing `pool_backing_oracle_id`: adds `"pool_backing_oracle_id": null`.
///   - Unknown `event_kind` values are left as-is (forward compat; callers treat as opaque).
///
/// Returns the migrated JSON string.
pub fn migrate_row(raw: &str, from_version: u32, to_version: u32) -> Result<String, String> {
    if from_version >= to_version {
        return Ok(raw.to_string());
    }
    let mut val: Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    if from_version < 1 && to_version >= 1 {
        if val.get("cost_type").is_none() {
            val["cost_type"] = Value::String("Overhead".into());
        }
        val["schema_version"] = Value::Number(1u64.into());
    }
    if from_version < 2 && to_version >= 2 {
        let kind = val
            .get("kind")
            .and_then(|k| k.as_str())
            .unwrap_or("")
            .to_owned();
        if kind == "BorrowRecord" || val.get("task_id").is_some() {
            if val.get("payment_proof_id").is_none() {
                val["payment_proof_id"] = Value::Null;
            }
        }
        if kind == "SettlementInstruction"
            || val.get("instruction_id").is_some()
            || val.get("entitlement_id").is_some()
        {
            if val.get("peg_rate").is_none() {
                val["peg_rate"] = Value::Number(0u64.into());
            }
            if val.get("pool_backing_oracle_id").is_none() {
                val["pool_backing_oracle_id"] = Value::Null;
            }
        }
        val["schema_version"] = Value::Number(2u64.into());
    }
    serde_json::to_string(&val).map_err(|e| e.to_string())
}

/// Check that `row["schema_version"]` exists and is readable by this runtime.
///
/// # Errors
/// - [`SchemaVersionError::Missing`] — the field is absent or not a number.
/// - [`SchemaVersionError::Unsupported`] — the version exceeds
///   [`CURRENT_SCHEMA_VERSION`].
pub fn validate_row_schema(row: &Value) -> Result<(), SchemaVersionError> {
    let version_val = row
        .get("schema_version")
        .ok_or(SchemaVersionError::Missing)?;

    let found = version_val
        .as_u64()
        .map(|v| v as u32)
        .ok_or(SchemaVersionError::Missing)?;

    if can_read_schema(found, CURRENT_SCHEMA_VERSION) {
        Ok(())
    } else {
        Err(SchemaVersionError::Unsupported {
            found,
            current: CURRENT_SCHEMA_VERSION,
        })
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // ── can_read_schema ───────────────────────────────────────────────────────

    #[test]
    fn current_version_is_readable() {
        assert!(can_read_schema(
            CURRENT_SCHEMA_VERSION,
            CURRENT_SCHEMA_VERSION
        ));
    }

    #[test]
    fn zero_is_always_readable() {
        assert!(can_read_schema(0, CURRENT_SCHEMA_VERSION));
    }

    #[test]
    fn future_version_is_unreadable() {
        assert!(!can_read_schema(
            CURRENT_SCHEMA_VERSION + 1,
            CURRENT_SCHEMA_VERSION
        ));
    }

    #[test]
    fn past_version_is_readable() {
        // If we bump CURRENT_SCHEMA_VERSION in the future, old rows must still pass.
        assert!(can_read_schema(1, 2));
        assert!(can_read_schema(1, 100));
    }

    // ── validate_row_schema ───────────────────────────────────────────────────

    #[test]
    fn valid_row_passes() {
        let row = json!({ "schema_version": 1, "kind": "CREDIT_DELTA" });
        assert!(validate_row_schema(&row).is_ok());
    }

    #[test]
    fn version_zero_passes() {
        let row = json!({ "schema_version": 0 });
        assert!(validate_row_schema(&row).is_ok());
    }

    #[test]
    fn missing_field_returns_error() {
        let row = json!({ "kind": "CREDIT_DELTA" });
        assert_eq!(validate_row_schema(&row), Err(SchemaVersionError::Missing));
    }

    #[test]
    fn non_numeric_field_returns_error() {
        let row = json!({ "schema_version": "v1" });
        assert_eq!(validate_row_schema(&row), Err(SchemaVersionError::Missing));
    }

    #[test]
    fn future_version_returns_unsupported() {
        let future = CURRENT_SCHEMA_VERSION + 1;
        let row = json!({ "schema_version": future });
        assert_eq!(
            validate_row_schema(&row),
            Err(SchemaVersionError::Unsupported {
                found: future,
                current: CURRENT_SCHEMA_VERSION,
            })
        );
    }

    #[test]
    fn migrate_adds_missing_fields() {
        let v0_row = r#"{"seq": 0, "kind": "CostRecord", "ts": 1000}"#;
        let migrated = migrate_row(v0_row, 0, 1).expect("migration must succeed");
        let val: serde_json::Value = serde_json::from_str(&migrated).unwrap();
        assert_eq!(
            val["cost_type"], "Overhead",
            "migration must add default cost_type"
        );
        assert_eq!(
            val["schema_version"], 1,
            "migration must set schema_version to 1"
        );
    }

    #[test]
    fn migrate_no_op_when_from_eq_to() {
        let row = r#"{"seq": 1}"#;
        let result = migrate_row(row, 1, 1).unwrap();
        assert_eq!(result, row);
    }

    #[test]
    fn negative_field_treated_as_missing() {
        // JSON -1 cannot be represented as u64, so as_u64() returns None → Missing.
        let row = json!({ "schema_version": -1i64 });
        assert_eq!(validate_row_schema(&row), Err(SchemaVersionError::Missing));
    }

    #[test]
    fn migrate_v1_borrow_row_adds_payment_proof_id() {
        let v1 = r#"{"task_id":"t1","ucr_amount":100}"#;
        let migrated = migrate_row(v1, 1, 2).expect("v1→v2 migration must succeed");
        let val: serde_json::Value = serde_json::from_str(&migrated).unwrap();
        assert!(
            val.get("payment_proof_id").is_some(),
            "payment_proof_id must be present"
        );
        assert!(
            val["payment_proof_id"].is_null(),
            "payment_proof_id must be null for legacy rows"
        );
        assert_eq!(val["schema_version"], 2);
    }

    #[test]
    fn migrate_v1_settlement_row_adds_peg_rate_and_oracle_id() {
        let v1 = r#"{"instruction_id":"inst-1","entitlement_id":"ent-1","amount_units":500}"#;
        let migrated = migrate_row(v1, 1, 2).expect("v1→v2 migration must succeed");
        let val: serde_json::Value = serde_json::from_str(&migrated).unwrap();
        assert_eq!(
            val["peg_rate"], 0,
            "pre-peg legacy rows must get peg_rate=0"
        );
        assert!(
            val["pool_backing_oracle_id"].is_null(),
            "pool_backing_oracle_id must be null for legacy rows"
        );
        assert_eq!(val["schema_version"], 2);
    }

    #[test]
    fn migrate_no_op_when_from_eq_to_v2() {
        let row = r#"{"seq": 2, "schema_version": 2}"#;
        let result = migrate_row(row, 2, 2).unwrap();
        assert_eq!(result, row);
    }
}
