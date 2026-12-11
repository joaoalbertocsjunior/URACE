# Sprint 166 — Borrow-gated reassembly

**Date:** 2026-12-11
**Status:** 🔲 Planned

## Goal

`FeatureEquityLedger::acquire()` returns a `ReassemblyKey` only after successful equity acquisition. This is the trust enforcement: pay-to-reconstruct, not pay-on-honor.

## Background

- `urace-exchange/src/feature_equity.rs:108-150` — `acquire(atom_id, borrower_id, units_bp) -> Result<(), EquityError>`; currently returns unit on success
- `urace-exchange/src/fragment.rs` — `reconstruct_atom()` created in Sprint 164
- The key insight: `reconstruct_atom()` must require a `ReassemblyKey`; the key is only issued on successful `acquire()`

## Changes required

### `core/crates/urace-exchange/src/feature_equity.rs`

Change `acquire()` return type:

```rust
pub fn acquire(
    &self,
    atom_id: &str,
    borrower_id: &str,
    units_bp: u64,
) -> Result<ReassemblyKey, EquityError>
```

New type in same file:

```rust
pub struct ReassemblyKey {
    pub atom_id: String,
    pub key_bytes: [u8; 32],  // HMAC-SHA256(equity_ledger_hmac_key, atom_id + borrower_id + timestamp)
    pub issued_at: u64,
}
```

### `core/crates/urace-exchange/src/fragment.rs`

Add gated variant:

```rust
pub fn reconstruct_atom_gated(
    frags: &[FeatureFragment],
    key: &ReassemblyKey,
) -> Result<Vec<u8>, FragmentError>
// verifies key.atom_id matches frags, then delegates to reconstruct_atom()
```

Mark `reconstruct_atom()` as `pub(crate)` — internal and test use only. Existing round-trip tests in Sprint 164 use it via `pub(crate)`.

## Acceptance criteria

```sh
cargo test -p urace-exchange -- borrow_gated
cargo test --workspace
```

Acquire equity → get key → `reconstruct_atom_gated` succeeds; no acquire → no key → `reconstruct_atom_gated` returns `Err`.

## What this closes

G116 (borrow is honor-system; no cryptographic enforcement). Today a node that holds shards can call `reconstruct_atom()` without ever acquiring equity. The key gate makes the equity check structurally unavoidable: without calling `acquire()`, no key exists, and `reconstruct_atom_gated()` cannot proceed.

## Dependencies

Sprint 164, Sprint 165
