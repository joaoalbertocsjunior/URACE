# Sprint 171 — Set borrow flow

**Date:** 2026-12-11
**Status:** ✅ Done

## Goal

`borrow_set()` atomically borrows all atoms in a set, distributes payment proportionally, returns all reassembly keys. Partial failure — one atom at capacity or refusing — fails cleanly with no payment taken for any atom.

## Background

- `urace-exchange/src/feature_equity.rs:108-150` — `acquire()` per atom; Sprint 166: now returns `ReassemblyKey`
- `urace-exchange/src/set_equity.rs` — `proportional_split_for_set()` from Sprint 170
- `urace-exchange/src/feature_set.rs` — `FeatureSet` from Sprint 169

## Changes required

### `core/crates/urace-exchange/src/set_equity.rs`

```rust
pub enum SetBorrowError {
    AtomBorrowFailed { atom_id: String, reason: String },
    PaymentDistributionFailed,
}

impl SetEquityLedger {
    pub fn borrow_set(
        &self,
        set: &FeatureSet,
        borrower_id: &str,
    ) -> Result<Vec<ReassemblyKey>, SetBorrowError>
    // attempt acquire() on all atoms in order
    // if any fails: release all previously acquired, return AtomBorrowFailed
    // on full success: trigger proportional_split_for_set(), return Vec<ReassemblyKey>
}
```

Atomic semantics are critical: the rollback path must release in reverse acquisition order to avoid partial state. The `release()` calls on rollback must not fail silently — log at WARN level if any release returns an error.

## Acceptance criteria

```sh
cargo test -p urace-exchange -- set_borrow_flow
cargo test --workspace
```

Full set borrow → all keys returned, all owners credited. One atom at capacity → all released, no payment taken (borrower balance unchanged).

## What this closes

G121 (no set-level borrow; multi-atom use requires N independent borrows with no atomicity). Without `borrow_set()`, a caller borrowing a 3-atom set could succeed on atoms 1 and 2 and fail on atom 3 — paying for two atoms it cannot use, with no refund path. Atomic semantics make all-or-nothing the only possible outcome.

## Dependencies

Sprint 166, Sprint 170
