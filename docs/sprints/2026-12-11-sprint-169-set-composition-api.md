# Sprint 169 — Set composition API

**Date:** 2026-12-11
**Status:** 🔲 Planned

## Goal

`FeatureSet` type + `compose_features()` in `FeatureCatalog`. Complex capabilities built from atomic primitives — no atom needs to model a composite concern.

## Background

- `urace-exchange/src/feature_catalog.rs:126-159` — `FeatureAtom` struct; `feature_catalog.rs:287-365` — `declare_atom()`
- `urace-exchange/src/feature_catalog.rs:77-103` — `Lifecycle` enum: sets can only compose `Active` atoms
- `urace-exchange/src/feature_catalog.rs:406-443` — `set_quality_proven()` — sets require all atoms quality_proven before they can be composed

## Changes required

### New file: `core/crates/urace-exchange/src/feature_set.rs`

```rust
pub struct FeatureSet {
    pub id: String,          // sha384(sorted atom_ids joined + purpose)
    pub atom_ids: Vec<String>,
    pub declared_purpose: String,
    pub created_at: u64,
}

pub enum SetCompositionError {
    EmptySet,
    DuplicateAtom,
    AtomNotFound,
    AtomNotActive,
    AtomNotQualityProven,
}
```

### `core/crates/urace-exchange/src/feature_catalog.rs`

```rust
impl FeatureCatalog {
    pub fn compose_features(
        &self,
        atom_ids: Vec<String>,
        purpose: &str,
    ) -> Result<FeatureSet, SetCompositionError>
    // validates all atoms active + quality_proven, deduplicates, returns set
    // set is not persisted to catalog — returned to caller for storage
}
```

### `core/crates/urace-exchange/src/lib.rs`

Export `feature_set` module and re-export `FeatureSet`, `SetCompositionError`.

## Acceptance criteria

```sh
cargo test -p urace-exchange -- set_composition
cargo test --workspace
```

Compose valid set; compose with deprecated atom → `AtomNotActive`; compose with unproven atom → `AtomNotQualityProven`; empty set → `EmptySet`.

## What this closes

G119 (no set composition; complex capabilities require god atoms). Without sets, every composite capability must be declared as a monolithic atom — this violates the separation principle and prevents proportional equity distribution across the actual component maintainers. Sets enable fine-grained ownership without requiring callers to manage multiple independent borrow flows.

## Dependencies

Sprint 164
